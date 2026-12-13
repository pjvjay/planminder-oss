# PlanMinder

A desktop day planner for macOS that rings like an incoming call when a block
of your day starts.

1. **Plan the day.** Prepared items ("Workout × 3", "Reading × 2") sit in a
   pane on the right. Drag one onto the timetable to plan it, or press on an
   empty time and drag to draw a block of the length you want. The dots on
   each item fill as you reach its weekly count.
2. **It rings.** When a block starts, a small window comes to the front and
   rings: **Answer**, **Running late** (ring again in 5, 10 or 15 minutes) or
   **Decline**. An unanswered ring stops by itself, repeats, and then the
   block is marked missed. When the ring closes, the keyboard goes back to the
   app you were in.

Five more parts can each be switched on or off in Settings → **Features**:

- **Calendars.** Sign in to Google or Microsoft 365, and your meetings appear
  in the timetable and ring like any other block, with a button that opens the
  meeting link.
- **Meetings on holidays.** Meetings that fall on a public holiday are pointed
  out, with free times nearby to move them to.
- **Places and travel time.** Give items and blocks a place, and PlanMinder
  suggests travel time wherever two blocks in a row are somewhere different. A
  block with travel time rings early: "Time to leave".
- **Buzz status.** While a block is in progress, your status in
  [Buzz](https://buzz.xyz) shows it ("🏋️ Workout until 18:00") and clears at
  its end. Off until you switch it on.
- **Buzz alerts.** When a block rings, reminderbot also sends you a direct
  message in Buzz, so Buzz alerts you on your computer and phone. Off until you
  switch it on.

PlanMinder never changes your calendars and never looks at your screen. The
planner and rings send nothing anywhere; what the other parts send, and only
once you use them, is under "What leaves your Mac" below.

Screens (from the browser preview, with sample data): [planner on a holiday](docs/screens/1-planner.jpg),
[ring](docs/screens/2-ring.png), [settings](docs/screens/3-settings.jpg),
[first run](docs/screens/4-first-run.jpg).

## Run it

Needs macOS 14 or newer, Node 20.19 or newer, pnpm, Rust 1.82 or newer, and
the Xcode command line tools (for the small Swift helper).

```bash
pnpm install
```

```bash
pnpm tauri dev
```

Build the app (the result is `src-tauri/target/release/bundle/macos/PlanMinder.app`):

```bash
pnpm tauri build
```

The build is not signed or notarized. On the Mac that built it the app opens
normally; copied to another Mac, macOS asks you to confirm before opening it.

On the first run PlanMinder offers some common starter items (Workout,
Reading, Walk and so on). Pick any, or start empty; every item can be renamed,
changed or removed later.

Closing the planner window hides it. PlanMinder keeps running in the menu bar
so that it can ring; quit it from the menu-bar icon. To have it open when you
log in, tick **Open PlanMinder when you log in** in Settings → Starting.

## Customising it

Everything is in **Settings**:

| Section | What you can change |
|---|---|
| Features | Calendars, Meetings on holidays, Places and travel time, Buzz status, Buzz alerts: each on or off |
| Ringing | How early it rings, for how long, how often it rings again, how many unanswered rings make a block missed, the ringtone, quiet hours |
| Starting | Whether PlanMinder opens when you log in (macOS, installed app only; changes at once, without Save) |
| Week | Whether the week starts on Monday or Sunday, and which days are working days |
| Calendars | How many days of meetings are filled in (1 to 60, 14 by default), how often calendars are read (every 5 to 60 minutes, 10 by default), and the sign-ins |
| Meetings on holidays | How far ahead holidays and meetings are read (14 to 180 days, 60 by default) |
| Places and travel time | Your home address, how you get around, and whether Apple Maps is asked |
| Buzz status | Whether the status shows the block's name or only "Busy" |

Each prepared item has its own name, symbol, colour, usual length, weekly
target, place, a note shown when it rings, and a choice to start quietly
without a ring.

## Rings

A ring stays above other windows only while it rings, and takes the keyboard.
Nothing is accepted for the first 0.6 seconds, so a key meant for the app
underneath cannot answer it. Nothing starts or opens without a click.

| To keep it quiet | What happens |
|---|---|
| **Pause…** in the header or the menu-bar icon | No rings until the pause ends. A block still running then rings late. |
| **Quiet hours** in Settings | Blocks begin without a ring and post a notification. |
| **Start quietly** on an item | That item never rings; it begins by itself and posts a notification. |

PlanMinder cannot read whether a macOS Focus (Do Not Disturb) is on: macOS
only tells apps signed with a special entitlement. Its notifications are held
back by macOS during a Focus like any other app's, but a ring window is not.
Use quiet hours or the pause switch for those times.

## Drawing a block

Press on an empty time in the timetable and drag down or up. The block grows
in quarter hours and stops at the blocks around it. On release a dialog asks
what it is: a name of its own, or one of the prepared items. **Cancel** (or
Esc) leaves nothing behind. Dropping the **One-off block** card on a time
opens the same dialog.

## Calendars

Settings → **Calendars** signs you in to Google and to Microsoft 365. You sign
in on the provider's own page in your browser; PlanMinder never sees a
password. It only reads: it cannot change or create events.

- Events of the calendars you tick are filled in for today and the days after
  it (14 unless you change it), and read again every few minutes (or with
  **Sync now**).
- All-day events, cancelled events and events you declined are left out,
  except public holidays (see "Meetings on holidays").
- A meeting rings when it starts. If it has a meeting link (Teams, Meet, Zoom,
  any https link), the ring offers **Answer and open the meeting**, which opens
  the link only on that click.
- A calendar block follows the calendar: its name and time are changed there.
  If the event is moved, the block moves; if it is deleted, the block goes,
  unless it already started. **Skip** on a block stays skipped through later
  reads of the calendar. If the block itself is removed and read again (its
  calendar or the Calendars feature switched off and on, the account
  reconnected, the event cancelled and restored, or the number of days filled
  in lowered and raised), the meeting comes back as planned.
- Calendars can double-book. Blocks that overlap are shown side by side, and
  each rings in turn.
- Per calendar you choose whether its events ring or start quietly.
- Switching the Calendars feature off removes the meetings still to come from
  the timetable; the sign-ins stay until you disconnect them.

### Setting up sign-in

PlanMinder signs in with app registrations of your own, so no third party sits
between you and your calendars. Each takes a few minutes, once.

**Google**

1. In the Google Cloud console, enable the **Google Calendar API** for a
   project of yours.
2. On the **Clients** page choose **Create client**, type **Desktop app**. It
   shows a client ID and a client secret.
3. Paste the client ID into Settings → Calendars. Put the client secret in the
   keychain (it asks for the secret; PlanMinder never shows it):

```bash
security add-generic-password -U -s PlanMinder -a google-client-secret -w
```

4. Press **Connect Google** and finish in the browser.

If the project's audience is "External" and still in testing, Google ends a
sign-in after seven days and you connect again; an "Internal" (Workspace) or
published project does not have that limit.

**Microsoft 365**

1. In the Microsoft Entra admin center open **App registrations** → **New
   registration**.
2. Add a redirect URI of type **Public client/native (mobile & desktop)** with
   the value `http://localhost`.
3. Under **API permissions** add Microsoft Graph → Delegated →
   **Calendars.Read**. If your organisation does not let people consent to
   apps themselves, an administrator grants it there once.
4. Paste the Application (client) ID and the Directory (tenant) ID into
   Settings → Calendars, press **Connect Microsoft 365** and finish in the
   browser.

**Disconnect** removes the sign-in from the keychain and the account's
upcoming meetings from the plan. To withdraw the permission itself, remove the
app's access in your Google or Microsoft account.

## Meetings on holidays

1. **Add your country's holidays to the calendar you sign in with.** In
   Outlook on the web: Calendar → **Add calendar** → **Holidays** → your
   country. In Google Calendar: **Other calendars** → **+** → **Browse
   calendars of interest** → **Regional holidays**. In classic Outlook for
   Windows: File → Options → Calendar → **Add Holidays**, which copies them
   into your main calendar in the "Holiday" category.
2. **PlanMinder finds it at the next sync.** A holiday calendar (Google's
   `…#holiday@group.v.calendar.google.com` calendars, or any calendar whose
   name has "holiday" in it) is switched on by itself. Its days never become
   blocks. In other calendars, all-day events in the "Holiday" category count
   as holidays too. An all-day event longer than four days is not taken for a
   holiday.
3. **Holidays and meetings are read further ahead** than the timetable is
   filled (60 days unless you change it), so there is time to move a meeting.

What you see:

- A **🎉 Meetings on holidays** card at the top of the right-hand pane lists
  meetings still to come on a holiday. For each it offers the same time on the
  nearest working day before and after the holiday that is free then: one of
  your working days, not a holiday, with no meeting or block at that time.
  Clicking a suggested day shows it in the planner.
- **Move it in Outlook / Google Calendar** opens the meeting on the
  calendar's own web page, where you move it. PlanMinder never changes the
  meeting or sends anything to the people invited. When someone else
  organizes the meeting, the card says so and the button reads **Open in …**,
  to ask them or propose a new time.
- **Keep it** stops pointing out that meeting.
- A holiday has a banner over the timetable that names any meetings still on
  it, and the week strip marks it.

Your own blocks on a holiday are not pointed out: planning a workout on a
holiday is fine.

## Places and travel time

An item, a block of your own and a calendar event can each have a **place**:
an address or a place name ("City Gym, 5 Main St"). A block that follows an
item is at the item's place unless you give that block another one. A
calendar event's place comes from the event's location; a link or "Microsoft
Teams Meeting" and the like do not count as a place.

Going through a day in order, wherever a block is at a different place from
the one before it, that is a trip. With **Home, or where your day starts**
filled in, the day's first place is a trip too, from home. For each trip
nobody has decided about, PlanMinder shows a **Getting there** card ("About 25
min by car from City Gym. Leave by 18:05.") with **Add 25 min** and **Not
needed**, and a dashed band above the block in the timetable. Once added, the
block rings that much earlier as **Time to leave for …** with **Leaving now**
in place of Answer. Open the block to change the minutes, say no travel is
needed, or clear the decision.

**Where the times come from.** With **Look travel times up with Apple Maps**
on, the helper asks Apple's maps service for each trip and the answer is kept,
so the same pair of places is not asked about again. The estimate is for the
moment it was looked up, by the way of travelling chosen in Settings; it does
not know about rush hour at the time of the block. With lookups off, you enter
the minutes yourself.

## Buzz status

[Buzz](https://github.com/block/buzz) is an open-source team workspace on the
Nostr protocol. With **Buzz status** on, PlanMinder keeps your Buzz status in
step with your day:

- When you answer a block's ring, start it by hand, or it starts quietly, your
  status becomes the block's emoji, name and end time: "🎯 Deep work until
  10:30". Buzz clears it
  at the block's end by itself, even if PlanMinder is not running then.
- Ending or skipping a block early clears it. A block that is ringing, missed
  or only planned does not change your status.
- Meetings from your calendars always show as "📅 In a meeting until …",
  without their titles. With **Show the block's name** off, your own blocks
  show as "Busy until …".

PlanMinder sets the status with the `buzz` command that comes with Buzz
desktop, so it never holds your Nostr key: the command acts as you once it is
paired with Buzz desktop. Pair it once in Terminal and approve the request in
Buzz:

```bash
buzz auth desktop pair
```

The command is looked for in Buzz.app and on your PATH. It sets the status
in the community that Buzz desktop pairs it with. If setting the status does
not work (Buzz is not running, or the command is not paired), Settings → Buzz
status says why, and PlanMinder tries again five minutes later or as soon as
the status should change.

## Buzz alerts

Buzz never alerts you about a message signed with your own key, so an alert
cannot come from the `buzz` command acting as you. It comes from a bot of its
own instead, **reminderbot**, the way Buzz's example bots work:

1. In Settings → **Buzz alerts**, press **Make reminderbot**. PlanMinder makes
   a key pair with the Mac's `openssl`; the secret key goes into your keychain
   (item `PlanMinder` / `buzz-bot-key`) and the public key is shown as an
   `npub…`.
2. Pair the `buzz` command with Buzz desktop (see "Buzz status" above) so
   PlanMinder knows your key and your relay.
3. Add reminderbot's `npub` as a member of your Buzz community. Only the
   owner or an admin can: in Buzz desktop through the community's invite or
   member settings, or on the relay's server with Buzz's own admin tool,
   `buzz-admin add-member <npub>`. (A paired `buzz` command cannot do it:
   Buzz desktop does not sign membership changes for local tools.)
4. Press **Send a test alert**. A direct message from reminderbot should
   arrive, and Buzz alerts you about it.

From then on, when a block starts ringing (once per block, and again after
**Running late**), reminderbot sends you "🎯 Deep work starts now
(09:00–10:00).", or "Time to leave for …" for a block with travel time, with
the item's note under it. Calendar meetings keep their titles here, because
only you get the message. Quiet hours and items that start quietly send
nothing, as they do not ring.

reminderbot signs its messages through the `buzz` command, which gets the key
in its environment for that one run (never on the command line). Removing it
is removing its member entry in Buzz; deleting the keychain item makes
PlanMinder make a new one next time.

## What leaves your Mac

| Part | What is sent, and where |
|---|---|
| Planner and rings | Nothing |
| Calendars | Your sign-in, to Google (`accounts.google.com`, `oauth2.googleapis.com`) or Microsoft (`login.microsoftonline.com`), and requests to read your calendars (`www.googleapis.com`, `graph.microsoft.com`). Event descriptions and guest lists are never requested |
| Places and travel time, with Apple Maps on | The two places of each trip, and your home address if set, to Apple's maps service |
| Buzz status | Your status (the block's emoji, name or "Busy", and its end time) to your Buzz community, through the `buzz` command. Calendar meeting titles never go |
| Buzz alerts | A direct message to you from reminderbot, PlanMinder's own Buzz identity, when a block rings: its name, time, place and note, a meeting's title included. It is stored on your Buzz relay like any message |

| What | Where it is kept |
|---|---|
| The plan, settings and remembered travel times | `planminder.db` (SQLite) in `~/Library/Application Support/io.github.pjvjay.planminder-oss/`, with a small `planminder.log` beside it |
| Google client secret | keychain item `PlanMinder` / `google-client-secret`, put there by you |
| reminderbot's key | keychain item `PlanMinder` / `buzz-bot-key`, made by the app; its public key is in the settings |
| Sign-in (refresh) tokens | keychain items `PlanMinder` / `google-refresh-token` and `microsoft-refresh-token`, written by the app |
| Opening at login, when on | `~/Library/LaunchAgents/io.github.pjvjay.planminder-oss.plist`, which tells macOS to open the app at login; switching it off removes the file |
| Access tokens, holidays and the coming weeks' meetings | memory only |

Set `PLANMINDER_DATA_DIR` to keep the plan in another folder (handy for a test
copy beside your real one).

## Where things are

| Path | What |
|---|---|
| `src-tauri/src/engine.rs` | When a block rings and what each answer does, pause and quiet hours, and what the Buzz status and alerts say. No windows or clocks inside, so it is unit-tested |
| `src-tauri/src/oauth.rs` | Signing in to Google and Microsoft (browser, PKCE, tokens) |
| `src-tauri/src/calendars.rs` | Reading calendars and events, merging them into the timetable, and the holidays and meetings of the coming weeks |
| `src-tauri/src/travel.rs` | Which blocks need a trip, what is known about how long it takes, and the decision per block |
| `src-tauri/src/http.rs`, `secrets.rs` | The one way out to the network (system `curl`) and the one way into the keychain |
| `src-tauri/src/model.rs`, `store.rs` | What is stored, the settings and their limits, and the SQLite reading and writing |
| `src-tauri/src/buzz.rs` | Running the `buzz` command for the status and the alerts, reminderbot's key, and explaining a failure |
| `src-tauri/src/helper.rs`, `helper/helper.swift` | The app in front (to hand the keyboard back after a ring) and Apple Maps travel times |
| `src-tauri/src/login.rs` | Opening at login: the launch agent file, written or removed |
| `src-tauri/src/main.rs` | Windows, menu-bar icon, commands, the once-a-second loop |
| `src/planner/` | The planner window (React) |
| `src/ring/` | The ring window and its ringtone (made with Web Audio, no sound files) |
| `src/lib/plan.ts` | Drop, move, resize and draw rules for the timetable |
| `src/lib/travel.ts` | How a trip is worded and drawn in the planner |
| `src/lib/holidays.ts` | Meetings on holidays, and the free times suggested for them |

## Tests

```bash
cd src-tauri && cargo test
```

```bash
pnpm test
```

The Rust tests need no network and no accounts: sign-in and both calendar
services are tested against canned replies and stand-in servers on local
ports, and the Buzz status against a stand-in `buzz` script. One test touches the real keychain with a dummy item and is skipped
unless asked for: `cargo test keychain_round_trip -- --ignored`.

`pnpm dev` opens the planner in a browser with a stand-in for the Rust side
(nothing rings), which is handy for working on the screens. `?ready` in the
address skips the first-run choice. A pretend sign-in in Settings → Calendars
fills in sample meetings and a sample holiday. `http://127.0.0.1:1420/ring.html?ring=start`
(or `meeting`, `leave`, `test`) shows a sample ring.

## Licence

MIT. See [LICENSE](LICENSE).
