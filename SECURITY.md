# Security

**Found a hole?** Please use [a private report](https://github.com/sol-dev-abhi/nifty-terminal/security/advisories/new), not a public issue. Leave
keys, tokens and account details out.

Most important to us: anything that could send an order the user didn't confirm, get past the limits, leak a key or token, or let an AI tool do more than read.

**Leaked your own key?** Make a new API secret at [developers.kite.trade](https://developers.kite.trade/login) right away. Deleting a commit is not enough.

What the app does: keys are in `.env` and the daily token in `.kite_token`, both readable only by your user (on macOS and Linux) and ignored by git. They are sent only to
Zerodha's servers over TLS. There is no telemetry.

Only the latest release gets fixes.
