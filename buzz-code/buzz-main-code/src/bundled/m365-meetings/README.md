# M365 meeting alerts

Post alerts about Microsoft 365 (Outlook) meetings into a Buzz channel. Buzz
saves a webhook workflow that the relay runs; a Microsoft Power Automate flow
calls the workflow's unique URL when a meeting is created or about to start,
and the workflow posts your alert message to the channel.

## Getting started

1. Open **Meeting alerts** and choose **Set up meeting alerts**.
2. Pick the channel, keep or change the workflow name, and write the alert
   message. The message is posted exactly as written on every request.
3. Choose **Create workflow**, then copy the **webhook URL** and the one-time
   **X-Webhook-Secret** value from the dialog. The secret cannot be recovered
   later; to replace a lost or exposed one, delete the workflow on the
   Workflows page and set up a new alert.
4. In [Power Automate](https://make.powerautomate.com), create a flow with the
   Office 365 Outlook trigger **When an upcoming event is starting soon (V3)**
   (for start-time reminders) or **When a new event is created (V3)** (for
   scheduling announcements), and add an **HTTP** action: `POST` to the
   webhook URL, with `Content-Type: application/json` and `X-Webhook-Secret`
   headers. Turn on **Secure inputs** in the action's settings so the secret
   stays out of run history.
5. Save the flow and create a test event to confirm the alert posts.
6. Any Microsoft Teams, Zoom or Google Meet link in a message gets a **Join
   meeting** card. Its button opens the meeting and, in the desktop app on
   macOS or Windows, also opens [Wispr Flow](https://wisprflow.ai) so you can
   dictate notes with your Flow shortcut. Clicking the link itself only opens
   the meeting.

---

Detecting the meeting link in Power Automate (expressions are starting points;
check them against a test run):

- **Preferred: Microsoft Graph.** After the trigger, add the Office 365 Outlook
  action **Send an HTTP request** with `GET
  https://graph.microsoft.com/v1.0/me/events/<the trigger's event Id>?$select=subject,start,end,onlineMeeting`.
  The join link is `body('Send_an_HTTP_request')?['onlineMeeting']?['joinUrl']`,
  and it is empty for meetings without an online meeting.
- **Fallback: the event body.** Classic Teams invitations contain a
  `https://teams.microsoft.com/l/meetup-join/` link. This expression extracts it,
  or returns an empty string:

  ```
  if(contains(triggerOutputs()?['body/body'], 'https://teams.microsoft.com/l/meetup-join/'),
     replace(concat('https://teams.microsoft.com/l/meetup-join/',
       first(split(last(split(triggerOutputs()?['body/body'], 'https://teams.microsoft.com/l/meetup-join/')), '"'))),
     '&amp;', '&'),
     '')
  ```

  Newer `https://teams.microsoft.com/meet/…` links, Zoom and Google Meet need
  their own checks, which is why Graph is preferred.
- Send the result in the HTTP action's body, for example
  `{"title": "…", "start": "…", "joinUrl": "…"}`. Whether the relay copies
  request fields such as `joinUrl` into the posted message depends on the relay;
  check with a test request. A message shows the Join card only when it
  contains the link.

The Wispr Flow hand-off opens the app through its `wisprflow://` address using
a fixed command declared by this plugin (`open` on macOS, `cmd /c start` on
Windows); nothing from the message is passed to it. Wispr Flow documents no
address that starts dictation, so the card opens the app and you start
dictating yourself. If Wispr Flow isn't installed, the meeting still opens and
the card says so.


Worth knowing on the Microsoft side:

- The HTTP action is a premium connector, so the flow's owner needs a Power
  Automate Premium licence.
- Outlook triggers watch only the connected account's calendar. For a team
  calendar, connect a shared mailbox or have each person run their own flow.
- Trigger outputs report times in UTC; convert them in the flow (for example
  with `convertFromUtc(...)`) if you include them in the request body.
- A Teams join link may not be a separate trigger output; check a test run. It
  can usually be extracted from the event body or looked up through Microsoft
  Graph.
- **When a new event is created** fires once for a recurring series, not per
  occurrence; **starting soon** is the better fit for reminders.

How it relates to Workflows: the alert is an ordinary webhook-trigger workflow
saved under your identity. It appears on the **Workflows** page (enable that
plugin to see it), where you can edit the message, turn it off, inspect run
history, or delete it. The alert message is configuration visible to channel
members — don't put secrets in it. Whether the relay expands `{{…}}` templates
from the request body into the message depends on the relay; send a test
request before relying on it.
