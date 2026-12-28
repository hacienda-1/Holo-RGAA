# `a11y.verify_replay`

`audit_id` and `account_id` are required and must not be blank.

In HTTP identity mode the request is refused before the replay unless the caller
has the `Lire` grant on `account_id` and `audit_id` is a stored audit bound to
that same account. Outside identity mode (stdio, shared token, no token) nothing
is checked against accounts or stored audits.

The replay reference is not compared with the audit's findings: the two
identifiers decide who may replay, not what is replayed.

Authentication values are supplied through `fill_values` for the current
replay only. The replay reference stores secret names, never secret values.
