# Batch webhooks: signature verification

When a batch finishes, the server POSTs the result to the callback URL you
registered. Because that endpoint accepts unauthenticated inbound requests
by construction, **anyone who learns the URL can forge a completion**. The
signature is what makes the callback evidence rather than a rumour.

## Asking for a webhook when creating a batch

`POST /v1/batches` accepts an optional `webhook` object, for this batch only:

```json
{ "urls": ["https://exemple.fr/"], "webhook": { "url": "https://hooks.exemple.fr/rgaa", "secret": "…" } }
```

- It takes precedence over the organization's registered webhook; without the
  field nothing changes.
- `url` must be a public `https://` URL without credentials; anything else is a
  `400` (the message never repeats the URL or the secret). `secret` is 1 to 256
  bytes and signs the delivery as described below.
- The secret is never returned by any route and never logged. It is stored with
  the batch so it can sign, and erased as soon as the completion delivery has
  been attempted (if the store stays unavailable it goes with the batch at
  expiry).
- Delivery is the same best-effort, two-attempt delivery as the
  organization webhook.
- The MCP tool `audit.batch_run` takes the same optional `webhook` (`url` + `secret`),
  with the same checks and the same delivery; its status and result never carry it.
  A campaign interrupted by a restart still gets its webhook, see
  [Deduplication and restarts](#deduplication-and-restarts).

## The headers

Each completion delivery also carries a stable identifier, see
[Deduplication and restarts](#deduplication-and-restarts).

```
x-rgaa-signature: t=1700000000,v1=3f9a…c2
```

| Part | Meaning |
|---|---|
| `t` | Unix seconds when the delivery was signed |
| `v1` | Lowercase hex HMAC-SHA256 |

## What is signed

```
HMAC_SHA256(secret, "<t>" + "." + <raw request body bytes>)
```

Two details are load-bearing.

**The `.` separator.** Signing `t ‖ body` with no delimiter makes
`("12", "3{…}")` and `("123", "{…}")` hash identical bytes, so a signature
issued for one timestamp is valid for another — which defeats the
timestamp check below. A byte that cannot occur in a decimal timestamp
removes the ambiguity.

**Raw bytes, not a re-serialization.** Hash exactly what arrived on the
wire. If you parse the JSON and re-serialize it before hashing, key order,
float formatting and escaping will differ from what the sender hashed and
every delivery will fail. Read the body as bytes *before* your framework's
JSON parser touches it.

## Verifying

1. Read `x-rgaa-signature`. Missing → reject.
2. Parse `t` and `v1`. Malformed → reject.
3. `abs(now - t) > 300` → reject as replay. Check the **absolute**
   difference: a timestamp far in the future is as suspect as a stale one,
   and `now - t` alone underflows on it.
4. Recompute the HMAC over `"<t>.<raw body>"`.
5. Compare in **constant time**. A byte-by-byte `==` that returns early
   leaks the expected digest one byte at a time through response timing.

Step 3 is not optional. A correctly signed body stays correctly signed
forever, so without a bound on `t` a captured delivery can be replayed at
will. The ±300s window is the usual allowance for clock skew between two
machines not running NTP against each other.

## Node

```js
import crypto from "node:crypto";

// express: app.post(path, express.raw({ type: "application/json" }), handler)
// so `req.body` is a Buffer, not a parsed object.
export function verify(secret, header, rawBody, now = Math.floor(Date.now() / 1000)) {
  if (!header) return false;

  const parts = Object.fromEntries(
    header.split(",").map((p) => p.trim().split("=", 2)),
  );
  const t = Number(parts.t);
  if (!Number.isInteger(t) || !parts.v1) return false;

  if (Math.abs(now - t) > 300) return false;

  const expected = crypto
    .createHmac("sha256", secret)
    .update(`${t}.`)
    .update(rawBody)
    .digest();

  const provided = Buffer.from(parts.v1, "hex");
  // timingSafeEqual throws on a length mismatch, so check first.
  if (provided.length !== expected.length) return false;
  return crypto.timingSafeEqual(provided, expected);
}
```

## Python

```python
import hashlib, hmac, time

def verify(secret: bytes, header: str | None, raw_body: bytes, now: int | None = None) -> bool:
    if not header:
        return False
    now = int(time.time()) if now is None else now

    parts = dict(
        p.strip().split("=", 1) for p in header.split(",") if "=" in p
    )
    try:
        t = int(parts["t"])
        provided = bytes.fromhex(parts["v1"])
    except (KeyError, ValueError):
        return False

    if abs(now - t) > 300:
        return False

    expected = hmac.new(
        secret, f"{t}.".encode() + raw_body, hashlib.sha256
    ).digest()
    return hmac.compare_digest(provided, expected)
```

## Rust

The server's own implementation is `rgaa_api::webhook`, and
`webhook::verify` is the receiver-side function — usable directly if your
receiver is also Rust.

## Batch completion (#168)

Each organization registers one webhook URL and secret (`organizations.webhook_url`
and `webhook_secret`, set by an operator). When a batch of that organization
settles, the server POSTs, signed as above:

```json
{"event": "batch.completed", "delivery_id": "batch.completed:<batch_id>",
 "org_id": "…", "batch_id": "…", "state": "completed", "total": 3, "completed": 2, "failed": 1,
 "pending": 0, "excluded": 0, "error": null}
```

`state` is `completed` or `failed`; `failed` URLs inside a `completed` batch
are counted, not hidden. `org_id` is inside the signed bytes: check it equals
your own organization. HTTPS to a public host only, no redirects, at most
two attempts (network error, 429 or 5xx), each signed with a fresh
timestamp. Delivery is best effort with no persistent queue: if both
attempts fail the event is not resent, so confirm a missed one with
`GET /v1/batches/{id}`.

## Deduplication and restarts

Every completion delivery carries one identifier per batch,
`batch.completed:<batch_id>` (bytes of the batch id outside `A-Za-z0-9._-` are
percent-encoded, e.g. a space becomes `%20`), in the `x-rgaa-delivery-id` header and as
`delivery_id` in the signed body. It is the same on both attempts and on any
later delivery of that batch, so a receiver deduplicates on it: **store the ids
you have processed and ignore a repeat.** Delivery is at least once, never
exactly once: a process that dies after the receiver answered `2xx` but before
"delivered" was stored sends it again, with the same id.

- The server records "delivered" after a `2xx` and never sends that webhook
  again, including after a restart.
- `audit.batch_run` (MCP): when a restart interrupts a campaign, the next
  `audit.batch_status` or `audit.batch_result` read of it settles it as
  `failed` and delivers its webhook then (`"state": "failed"`), from the same
  code as a normal completion. The same read also delivers the webhook of a
  campaign that settled but whose server stopped before sending it.
- The secret is not kept for this: the server only resumes a delivery if the
  campaign record still holds the secret, which is erased once a delivery has
  been attempted. A webhook whose attempts all failed is therefore not
  retried at the next restart, and nothing is delivered when the secret is
  gone. Confirm a missed one with `audit.batch_status`.
- Two attempts at most, each signed with a fresh timestamp; only a network
  error, `429` or `5xx` is retried. Any other `4xx` is final.
- The resumed delivery runs in the background of the read that triggers it; the
  read itself does not wait for the receiver.
- Scope: "delivered" is recorded for `audit.batch_run`. Webhooks of
  `POST /v1/batches` carry the same id and headers but are not resumed after a
  restart.

The same facts stream live from `GET /v1/batches/{id}/events` (server-sent
events: `progress`, `url_completed`, `batch_completed`).

## Veille alerts (F-VEI-4)

`rgaa_api::alertes::LivraisonAlertes::envoyer` POSTs alerts with the same
header and signature, so the verifiers above apply unchanged. HTTPS only,
no redirects, at most two attempts (network error, 429 or 5xx), each
signed with a fresh timestamp. Nothing calls it on a schedule yet.

```json
{"alertes": [
  {"controle": "veille.certificat-expirant", "type": "certificat_expirant",
   "hote": "exemple.fr", "expire_le": "2027-01-01T00:00:00Z"},
  {"controle": "veille.nouveau-traceur", "type": "nouveau_traceur",
   "page": "https://exemple.fr/", "domaine": "tracker.example"},
  {"controle": "veille.regression", "type": "regression",
   "page": "https://exemple.fr/contact", "critere": "1.1"}
]}
```

Page URLs are sent without credentials, query string or fragment. The path
is kept.

## Rotating the secret

Accept either of two secrets during a rollover and retire the old one once
no delivery has been signed with it for longer than the 300s window.
