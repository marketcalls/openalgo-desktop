# Device sign-in: the mobile and TV apps

The OpenAlgo mobile app and the OpenAlgo TV app can sign in to OpenAlgo
Desktop with a short code instead of your API key. The app shows a code. You
approve it in OpenAlgo while you are signed in, and tick what the device may
do. The device never learns your API key. You see every device on **Connected
devices** and can sign any of them out at once.

Your API key keeps working exactly as before for TradingView, Amibroker,
ChartInk, Excel, Python and everything else. Device sign-in is an extra way in,
not a replacement. It works the same as on OpenAlgo web, with the Desktop
differences listed at the end.

## What you need

1. **Device sign-in turned on.** It is off on a new install and after an
   update until you turn it on in **System**, **Admin**, **Device sign-in**
   (`/admin/device-sign-in`): set the switch **Device sign-in**, then choose
   **Save changes**. It applies at once, with no restart.
2. **An API key on your account.** Create it in **System**, **API Key**. Devices
   use it
   inside OpenAlgo and never see it. Without one, Approve is disabled and the
   page says so.
3. **A way for the device to reach this computer:**
   - **On your home or office network:** turn on **Allow access from other
     devices** in **System**, **Server Settings** (it opens both the app and the
     market data feed), choose **Save** and restart OpenAlgo. Then give the app this computer's network address,
     for example `http://192.168.1.20:5000`. Use the IP address, not the
     computer's name. Plain `http` is accepted from your local network.
   - **Through the built-in ngrok tunnel:** the app can sign in and use the
     API at your ngrok `https` address. The live feed does not go through the
     tunnel, so live prices on the device need the local network.

## Signing in a device

1. In the app, enter your OpenAlgo address and start the sign-in. The app
   shows a code such as `BDKF-QRTW` and a QR code.
2. On a phone, tap **Approve in browser**. On a TV, scan the QR code with your
   phone, or open the address it shows in any browser. The link opens the
   approval page, `/device`, with the code filled in. On this computer you
   can also open **System**, **Connected devices**, use **Approve a sign-in with
   a code** and type the code into its eight boxes, one letter a box. The dash is
   drawn for you, and a code pasted whole, with or without its dash, fills
   every box.
3. Sign in to OpenAlgo if the page asks. No broker login is needed: a device
   belongs to your OpenAlgo account, not to today's broker session.
4. Check the page. It names the app ("This request says it is OpenAlgo
   Mobile"), the name the device gives itself, when and from which address the
   request came, and the permissions it asked for:

   | Permission | What the device may do |
   | --- | --- |
   | Market data | Quotes, depth, history, option chains, symbol search and the live feed's market data |
   | Account | Orders, trades, positions, holdings, funds and margin, and the live feed's order updates |
   | Trading | Place, modify and cancel orders, close positions and GTT orders |
   | Charts | Read the chart setup you save on `/trading` and your watchlists |

   **Trading is never ticked for you.** Tick it only if this device should
   place orders. The TV app does not ask for Trading at all unless it names it.
5. Press **Approve**. The device signs in within a few seconds.

Approving needs your password within the last 10 minutes. Signing in counts,
so a sign-in you start right after signing in approves at once; otherwise the
page asks you to confirm your password first. Five wrong passwords lock
approvals from that place for 15 minutes.

When the device's request came from a different network than the browser you
approve from, the page hides the code and asks you to type the code your
device shows, so a link someone sends you cannot be approved blind. Only
approve a sign-in you started yourself, just now, on a device in front of you.
Otherwise press **Deny**.

## Connected devices

**System**, **Connected devices** (`/devices`) lists every signed-in
device: its name, the app, its permissions, when and from where it was
approved and last used, and when it signs out if unused.

- **Sign out** ends that device at once. The API refuses it on its next
  request, and its live feed closes.
- **Sign out all devices** does the same for every device. Tick **Also replace
  the signing key** if you think a device's sign-in was stolen: every device's
  access token stops at once.

## How long a device stays signed in

- A device used at least once in 30 days stays signed in. After 30 days
  without use it must be approved again.
- **Trading lasts 90 days.** A device given Trading must be approved again 90
  days after its approval. Connected devices shows the date.
- **The daily broker logout does not sign devices out.** Until you log in to
  your broker again, the app's requests are answered as an API-key client's
  are when the broker is logged out.

| Signs every device out | Does not sign devices out |
| --- | --- |
| Changing or resetting your OpenAlgo password | Logging out of OpenAlgo (devices wait, see below) |
| **Sign out all devices** | The daily broker logout |
| A fresh start of OpenAlgo (Reset) | Regenerating your API key |

## When OpenAlgo Desktop is locked

OpenAlgo Desktop keeps its keys locked until you sign in on this computer:
after it starts and after every logout. While it is locked, devices cannot
sign in or use OpenAlgo. The app shows that OpenAlgo is not ready, and its
live feed closes with "OpenAlgo is locked". **Nobody is signed out.** When you
sign in on the computer again, devices carry on without a new approval.

A device that signs itself out while OpenAlgo is locked is signed out once
OpenAlgo is unlocked: the app sends the sign-out again.

## Turning it on and off

**System**, **Admin**, **Device sign-in** holds the switches. A change applies
as soon as you choose **Save changes**, in the app and on the live feed.

| Switch | New install and after an update | Effect |
| --- | --- | --- |
| **Device sign-in** | Off | On lets the apps sign in with a code. Off stops new sign-ins, makes the API and the live feed refuse device tokens, and closes every device's live feed. Your devices stay listed. |
| **Allow devices to trade** | On | Each device still needs **Trading** ticked when you approve it. Off allows read-only devices only. |

While device sign-in is off, **Connected devices** still lists your devices,
and **Sign out** and **Sign out all devices** still work.

## Troubleshooting

| What you see | What to do |
| --- | --- |
| The app says device sign-in is turned off | Turn it on in **System**, **Admin**, **Device sign-in** |
| The app says OpenAlgo is not ready or is locked | Sign in to OpenAlgo on this computer |
| The app cannot reach OpenAlgo on your network | Turn on **Allow access from other devices** in **System**, **Server Settings**, restart OpenAlgo, and use this computer's IP address. Check that your firewall allows OpenAlgo |
| Live prices do not arrive through ngrok | The live feed works on your local network only |
| "This code has expired or was already used." | Codes last 10 minutes and work once. Start the sign-in again on the device |
| Approve is disabled: "Create your API key on the API Key page first." | Create the API key, then approve |
| After the daily logout the app shows its broker message | Log in to your broker in OpenAlgo, as every morning |

## Differences from OpenAlgo web

- The settings live in **System**, **Admin**, **Device sign-in** only. There is nothing in
  `.env`, and no **Trusted proxies** or **Client IP header**: Desktop reads no
  forwarding header.
- Through the built-in ngrok tunnel a device signs in and uses the API, but
  not the live feed.
- Logging out locks OpenAlgo Desktop, so devices wait until you sign in on the
  computer again. On the web, devices keep working after a logout.
- **Also replace the signing key** stops device tokens only. AI clients keep
  using the access token from the **API Key** page.

The app team's notes are in [mobile.md](../mobile.md). The API side follows
OpenAlgo web's signed-in devices section of the API reference.
