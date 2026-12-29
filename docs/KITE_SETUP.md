# Get your Kite keys, step by step

Live prices come from Zerodha's **Kite Connect** API with your own keys. Facts below were checked on 29 December 2026;
prices and rules change, so trust Zerodha's pages over this one.

**You need**
- a Zerodha account with F&O enabled ([open one](https://zerodha.com/open-account)), with TOTP two-factor login switched on
- a Kite Connect app on the **Connect** plan: ₹500 a month per app. The free **Personal** plan has no live or
  historical data, so this app can't use it. [Compare plans](https://zerodha.com/products/api/)

## 1. Make a developer account

Go to **[developers.kite.trade/signup](https://developers.kite.trade/signup)**. This is a separate account from your Zerodha login.

<img src="images/kite-signup.png" width="380" alt="Kite Connect sign-up form: email, name, password, phone, state, optional static IP">

*Static IP whitelist* is only needed to place orders by API. Leave it empty if you just want data.

## 2. Create an app

Log in at [developers.kite.trade](https://developers.kite.trade/login), choose the Connect plan, then **My Apps → Create New App**:

| Field | What to enter |
|---|---|
| App name | anything, for example `my-terminal` |
| Zerodha Client ID | your Kite user ID, like `AB1234` |
| Redirect URL | `http://127.0.0.1:8000` (nothing has to run there) |
| Postback URL | leave empty |
| Description | anything |

Zerodha's own guide: [How do I sign up for Kite Connect?](https://support.zerodha.com/category/trading-and-markets/general-kite/kite-api/articles/how-do-i-sign-up-for-kite-connect)

## 3. Copy the key and secret

Open the app you made. It shows the **API key** and the **API secret**. The secret is like a password: never post it, send it to
anyone, or paste it into an AI chat.

## 4. Put them in nifty-terminal

```bash
nifty-terminal setup
```

It asks for both values and writes them to `.env` in your data folder, readable only by you.
(From source: `cargo run --release -- setup`, or copy `.env.example` to `.env` and edit it.)

## 5. Log in, once each trading day

```bash
nifty-terminal login
```

1. It prints a link to Zerodha. Open it and log in there with your user ID, password and TOTP. The terminal never sees them.
2. Your browser then goes to an address like `http://127.0.0.1:8000/?request_token=…&action=login&status=success`. The page won't load.
   **That's expected.**
3. Copy the whole address, paste it in the terminal, press Enter. Do it quickly: the token works once and only for a few minutes.

You're connected until about 6 the next morning. Then log in again: this is Zerodha's rule for every app.

## 6. Start

```bash
nifty-terminal                # NIFTY
nifty-terminal banknifty      # or sensex
```

Best started before 09:15. If you start later, it fills in the day so far by itself in about a minute.

## When something goes wrong

| You see | Do this |
|---|---|
| `KITE_API_KEY missing` | run `nifty-terminal setup` |
| `403 … Incorrect api_key or access_token` | the daily login ran out: `nifty-terminal login` |
| `Token is invalid or has expired` while logging in | open the link again and paste the new address faster |
| `invalid checksum` | the API secret in `.env` is wrong |
| `Insufficient permission` or no prices | the app is on the Personal plan: it needs Connect |
| `FEED DOWN` in the header | it reconnects by itself. If it stays: another copy is running. Kite allows 3 connections per app and one terminal uses all 3 |
| orders refused because of the IP | Zerodha accepts API orders only from a static IP you registered in your developer profile. Data works from anywhere. [FAQ](https://support.zerodha.com/category/trading-and-markets/general-kite/kite-api/articles/kite-connect-api-faqs) |

**Keys leaked?** Open the app at developers.kite.trade, make a new API secret, and run `login` again. To cut off a running session, log
out of all apps in Kite.

Kite's API reference: [introduction](https://kite.trade/docs/connect/v3/) · [login](https://kite.trade/docs/connect/v3/user/) ·
[live data](https://kite.trade/docs/connect/v3/websocket/) · [limits and errors](https://kite.trade/docs/connect/v3/exceptions/)
