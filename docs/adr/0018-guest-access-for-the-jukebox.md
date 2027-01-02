# ADR-0018: Jukebox guests get a separate, short-lived pass, not an account

## Status
Accepted (2027-01-01)

## Context
Guests at home should be able to ask for songs from their own phone, without an account. Until now, everything that
searches the library or changes what plays needs a signed-in user. DLNA does serve the library without one, but it is
off by default and read-only.

Constraints:
- BoogieBox stays on the home network (ADR-0002) and uses plain HTTP, so traffic can be read by others on that network.
- A phone browser can't be expected to install anything or accept a certificate.
- The Play On queue belongs to one user per speaker, and another user has to confirm before taking it over.

## Decision Drivers
- A guest can do nothing but search, ask, and see the queue
- A mistake in a future route must not open it to guests
- Joining takes one scan and a name
- Nothing to clean up after the party

## Options Considered

### Option A: a "guest" role on normal user accounts
Pros:
- Reuses sign-in, sessions and the user list

Cons:
- Nearly every route accepts any signed-in user, so each one would have to refuse guests, and so would every new one
- Leaves accounts, history and settings rows behind

### Option B: a separate guest pass, known only to the jukebox routes
Pros:
- Guests are refused everywhere else without any extra check
- Lives in memory and ends with the jukebox

Cons:
- A second, smaller sign-in to maintain and test
- A server restart ends the jukebox

### Option C: an open page without a code
Pros:
- Nothing to scan

Cons:
- Anyone on the network can add songs at any time, and there is nobody to block

### Option D: guests use a Subsonic app with the host's password
Pros:
- No new code; the Subsonic jukebox exists

Cons:
- Gives guests the host's account, including playback control and streaming

## Decision
We will use Option B, off until an admin allows it.

**Who may start one.** Any signed-in user, on a Play On speaker they are using. One jukebox per speaker.

**Getting in**
- The QR code holds a random 128-bit code after the `#` of the address, so browsers don't send it with the page request
  and it stays out of logs. The page then exchanges it for a guest cookie (`HttpOnly`, `SameSite=Strict`, limited to
  the jukebox guest routes).
- The server keeps only hashes of both, in memory.
- Guest routes answer only LAN addresses (`is_lan_ip` on the connecting address). They also refuse a request whose
  forwarding header names an address outside the LAN. With the setting off, they answer 404.

**What the pass opens**
- `/api/jukebox/guest/*` only, through its own `JukeboxGuest` extractor. `AuthenticatedUser` never accepts it, and
  `JukeboxGuest` never accepts a user session.
- Guests can search all music, see the current song, the next ten songs and their own requests, ask for a song, and
  withdraw a request. They can't control playback or volume, stream audio, or see playlists or users on their page.
- Answers hold id, title, artist, album, length and cover. No paths, file details, ratings or user names.

**Limits.** 30 guests, 3 waiting requests per guest, 50 waiting in total, 2 searches a second per guest, 10 joins a minute
per address. Names have 1-24 characters without control characters; search text has at most 100.

**In the queue**
- Requests run through the host's Play On session, so the takeover rule keeps working. They play after the current song
  and take turns between guests. The host can require approval, remove requests and block guests.
- Requested songs don't count in the host's history, play counts or scrobbles.

**When it ends.** When the host ends it, after 12 hours, when the server restarts, when an admin turns the setting off,
or when another user takes over the speaker. Ending it makes the code and all passes useless at once.

**Before guests are let in**, every route that changes something must require a sign-in, apart from signing in and
first-run setup. A test walks all routes and fails when a new one is open and not on a short, explained list. A second
test walks them with a guest pass and expects the same answer as with no pass at all.

## Rationale
With a separate type, the safe result is the default: a route that forgets about guests refuses them. With a guest role
it would let them in.

## Consequences
- The pass protects against guests and strangers with a browser, not against someone recording traffic on the same
  network. What they could gain is the right to ask for songs until the jukebox ends.
- Anyone who gets a photo of the QR code and is on the network can join.
- Blocking is a courtesy, not a barrier: a blocked guest can scan again under another name. Starting a new jukebox gives
  a new code.
- Guests can search all music, because there are no per-library rights yet.
- Guests have to be on the same network. Many routers keep guest Wi-Fi apart from it, so the host's page says so. Inviting
  guests onto the main network also shows them whatever BoogieBox shows without a sign-in, such as the user names on
  the sign-in page.
- "This browser" and "This PC" as outputs are left for later: their queue lives in the web client.
- Opening the jukebox to the internet would need a new ADR, like everything else under ADR-0002.

## Related
- ADR-0002 (LAN-only), ADR-0006 (wording approval)
- `server-rs/crates/boogiebox-server/src/auth.rs`, `server-rs/crates/boogiebox-server/src/remote/`
- `wip/year-recap-guest-jukebox-plan.md`, part B
