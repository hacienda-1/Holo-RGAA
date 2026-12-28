# `a11y.verify_replay`

`audit_id` and `account_id` are required. The audit must be stored and bound to
the supplied account. In HTTP identity mode, the request is refused unless the
caller has the `Lire` grant for that account; the audit binding is checked
before dispatching the replay.

Authentication values are supplied through `fill_values` for the current
replay only. The replay reference stores secret names, never secret values.
