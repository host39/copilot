# Encrypted Accounts

An account can keep all of its data sealed with a key that the server never has. [ADR-013](./adr/013-encrypted-accounts.md) says why it works this way and what it does not protect. This page describes what the server and an app exchange under `/api/encryption`.

## The Gate

An account is encrypted from the moment it has a key, which the app stores sealed in rsauth's vault (`/api/auth/vault`). From then on every route with a person's own data answers `422` with `ENCRYPTION_REQUIRED`. A new route is behind this gate unless it is mounted next to it in `packages/routes/src/routes/mod.rs`. Not behind it are rsauth's routes, `/api/encryption`, and what administrators decide about the operator's connections.

`GET /api/encryption` tells the key's id, the phase, and the version of the last change.

| Phase | Plaintext on the server | Sealed records |
| --- | --- | --- |
| none | Complete | None |
| `sealing` | Complete, does not change | Being written |
| `sealed` | None | Complete |
| `opening` | Kept aside until it is complete | Complete, do not change |
| `opened` | Complete | None |

One side is complete in every phase. Any device can therefore finish what another one left, or undo it with the `DELETE` request of the step.

## Records

A sealed record has an id, a kind, a version, the id of its key and its ciphertext. The kinds are the numbers of `RecordKind` in `packages/core/src/domains/encryption/layout.rs`. The server gives no meaning to them, and a deleted record is also a sealed one.

- `GET /records?after=<version>` answers the next records by version. Ask again with the last version until an answer is empty.
- `POST /records` takes changes. Each names the version it was made from (`base`, 0 for a new record). The answer has the new version of each, or `null` where the server has another version. The app then loads the changes and decides again.
- `GET`, `PUT` and `DELETE /files/{id}` move the content of files, with the id of the key in `x-key-id`. A file's name, type and hash are in its record.

A record that is sealed with another key than the account's current one is refused (`ENCRYPTION_KEY_REPLACED`).

## Turning It On

1. The app asks `GET /seal` whether the account can be encrypted, then creates the key in rsauth's vault, with a recovery key. A person who shares tool servers with others stops that first (`SHARES_TOOL_SERVERS`). When the server refuses after the key was made, the app says so and tries again until the person cancels.
2. `POST /seal` waits for requests under way, stops answers that are being written, and freezes the plaintext. Schedules no longer start.
3. `GET /plain?kind=<kind>&after=<id>` and `GET /plain/files/{id}` give the plaintext, one kind after the other. The app seals and sends each record and file.
4. `POST /seal/finish` compares the ids. When something is missing it answers `RECORDS_MISSING`, and the app starts again. Otherwise it deletes the plaintext.

Sign-ins and passwords for tool servers that others share are deleted too, because an encrypted account cannot use those servers.

## Turning It Off

1. The app loads all changes, then sends `POST /open` with the version it has. A later change on the server refuses it.
2. `POST /open/records` and `PUT /open/files/{id}` send everything in plaintext. The server keeps it aside.
3. `POST /open/finish` puts all of it into the tables in one transaction and deletes the sealed records. If a row breaks a rule or a file is missing, nothing changes (`RECORDS_INVALID`).
4. `GET /disable` says whether the key can be deleted. Only then the app signs the end of the key and sends it with `POST /disable`. rsauth's own route for that is closed, because it does not know whether records still need the key.

The other devices of the account then ask the person once whether encryption was turned off.

A plaintext record is the rows of one thing, by table: a chat with its tools, approvals and summary, for example. The same layout moves the rows in both directions, so a new column has to be added to it. The test `every_column_is_sealed_or_left_out_on_purpose` in `packages/database/tests/schema/encryption.rs` fails until it is there or listed as left out. A row whose assistant, chat or tool server is gone is dropped or loses the reference, as if that had been deleted on the server.

The text that a search made from documents, and the vectors of it and of the notes, are not moved. The server makes them again. The text of scanned pages is moved, because reading them costs money.

## What the Server Can See and Do

The server has no key, but it stores and delivers the records. It sees this of an encrypted account:

- The kind of each record (chat, message, persona, schedule and so on), its size, how many there are, and when each was made and changed. From that it can tell when a person writes, how long answers are and when schedules run.
- The size of each file, and that it belongs to the account.
- The network address of each device, sign-ins and what administrators decide.

It does not see which records belong together, any name, title or text, which AI provider or tool server the account uses, or what goes there.

A server that somebody took over can do this:

- **Withhold or delete records.** A new device cannot notice it. A device that knows a later state fetches everything again and sends back what is newer there, which also repairs a server that was restored from a backup.
- **Lie about whether the account is encrypted.** A device that knows the account does not turn encryption off, replace its data or send plaintext because the server says so. It shows a message and waits for the person. An end that a device signed proves nothing later, because the server can refuse it and show it when encryption goes on. The app therefore believes it only while the person is turning encryption off on this device, and signs one at no other time. A device that has never seen the account has only the server's word, so check that Settings, Encryption says it is on before you write there.
- **Change the plaintext before encryption was turned on**, and keep a copy of it. Encryption protects what is written afterwards.
- **Serve another web page.** That is why no browser gets the key.

A replaced key opens nothing on a device any more, once everything is sealed with the new one. Until then, whoever has both the old key and the server could still add records.

## In the App

The window of an app sends every request to the app itself (`packages/device`). The app answers `/app` and, for an unlocked account, everything about the person's own data. The rest goes to the server: sign-in, administration and accounts that are not encrypted.

| Request | What it does |
| --- | --- |
| `GET`, `PUT /app` | The server that the app is connected to. Changing servers signs you out and clears only an open, verified account of this generation |
| `GET /app/encryption` | Where encryption stands, how many changes wait, and the ways to unlock |
| `POST /app/encryption/recovery-key` | Makes a recovery key, which the person writes down first |
| `POST /app/encryption`, `DELETE /app/encryption` | Turns encryption on or off |
| `PUT /app/encryption/key` | Replaces the key. Other devices have to unlock again |
| `POST /app/encryption/unlock` | Unlocks with the passphrase, the recovery key or the sign-in password |
| `/app/connections` | The account's own connections to AI providers and the models each one offers. A key is never sent back to the page, and another address needs it entered again |

- The key stays in the secret store of the system. The database on the device has a key of its own, sealed with the key of the account.
- The app works without the server. Changes wait and are sent later. When two devices changed the same record, the later change wins, and a deletion always wins.
- Turning encryption on or off goes on after a lost connection or a restart, on this device or another one.
- The models of the account's own connections end when encryption is turned off, because plain accounts use the operator's.

### Moving to This Build

An earlier installation uses a different account format. Keep the old client, profile, system keyring and deployment together. Sign in again on the new client and set up account encryption again on the [fresh installation](./SELF-HOSTING.md#upgrades). Even at the same server address, a new account starts separately. The app leaves unreadable and earlier-generation stores in place.

The new client uses `accounts-v2/` for account files, `Copilot` / `accounts-v2-<uuid>` for the keyring entry and `copilot.token.accounts-v2` for its native session. `app.json` stores the server address only.

### Tool Servers

The app calls the account's tool servers itself. Those that an administrator shares, and programs on the server, are off. A program on the computer runs where it was added, and other devices of the account cannot use it.

A sign-in with OAuth does not touch the Copilot server, which would see the tokens. The browser comes back to `http://127.0.0.1:47823/oauth/callback/...` on the device, where the app listens only while a sign-in is on its way, for ten minutes at most. No code has to be typed. What follows from this:

- A client that you register by hand needs this address as its redirect URI. The tool server's page shows it after the first attempt.
- A tool server on the internet can only name sign-in addresses on the internet, not ones in your own network.
- An authorization server that takes nothing but a client document on the web does not work without such a client.
- Another program on port 47823 stops the sign-in with a message.
- Android may stop an app in the background. The page in the browser then loads only when Copilot is open again. This was not tried on a phone.

### Documents

Each device reads the account's documents itself, once Read Documents is on in Settings, Features. It works like the server does ([ADR-012](./adr/012-optional-rag.md)) and finds the same passages, with these differences:

- The process that reads a file is the Linux app itself, or on Android a program inside the APK. Both have the limits that the server's has.
- The text, the pieces for the search and the vectors, those of the notes included, stay on the device. Another device makes its own, so a person pays an embedding model once per device. The text of scanned pages is shared, sealed, so a page is paid for once unless two devices read it at the same time.
- The models are chosen in Settings, AI Connections. Whoever chooses one is the person whose documents it gets, so there is no price and no question before it starts. A document with many scanned pages still waits until Read Scans is pressed.
- Vectors are compared one by one, without an index.

With 10,000 messages and 1,000 pages (2,000 pieces, 1,536 numbers each) in the encrypted database, the first search in files took 12 ms, in chats 33 ms and by meaning 45 ms, and later ones under 20 ms. This was measured on a server's processor with a release build. It was not measured on a phone.

### Schedules

The server cannot run a schedule it cannot read, so an open app does, with the same assistants, agents and tools as in a chat. When several devices are open, one takes the run: it saves the schedule with its next time, and the server accepts only one change of a version. All that the server learns is that a schedule changed, and when.

- A device takes a run only while it reaches the server and has every change. Without a connection no schedule runs, because another device may have taken the run.
- A run that is more than an hour late counts as missed. The schedule says what happens then: it runs once as soon as an app is open (the default), however many runs were missed, or it is skipped. The Scheduled list shows a missed run with its time.
- When an app is closed during a run, the chat keeps what was written and can be continued. The schedule shows the run as failed, at the latest after 35 minutes on another device.
- **Linux:** Keep Running When the Window Is Closed, in Scheduled, hides the window instead of ending the app. Opening Copilot again brings it back. Quit Copilot, on the same page or in the menu of the app's icon, ends it. The app does not start with the computer, which the desktop's own settings for startup programs can do.
- **Android:** schedules run only while Copilot is on the screen, or for a moment after. Since Android 14 the system [freezes an app](https://source.android.com/docs/core/perf/cached-apps-freezer) ten seconds after it is out of use and closes its connections. The ways around that are a permanent notification, which Android [ends after six hours a day](https://developer.android.com/develop/background-work/services/fgs/timeout) for work that moves data, or short jobs at times that Android chooses. Neither keeps a schedule on time, so Copilot does not use them. For schedules that have to run on time, keep the Linux app open on a computer that stays on.

### Retention

The rules of Settings, Retention are sealed like everything else, so an open app applies them, once a day and on one device only. That device has to reach the server, reads the changes of the others first, and goes by its own clock. Closing threads that nobody uses, and deleting closed ones after 7 days, work the same way, but any open app does it. The server learns that messages were deleted, not why.

### Threads on Two Devices

Two devices can use the same thread while neither hears of the other. When their changes meet, no message goes that no note covers:

- Questions are put in order by time, and each one keeps its answers behind it. While a device writes an answer, the messages of others wait.
- One of two summaries stays, with its notes. Messages that it did not read are moved behind it, so the next one reads them. The other summary's notes are hidden on every device until the summary that stays covers the same messages, and then deleted.
- A thread that one device closed and another one used afterwards is open.
- A thread whose messages one device deleted 7 days after closing it, and another one used without a connection, goes on there as a new thread with the same messages. The old one keeps its notes.
- Before a device deletes the messages of a closed thread, it asks the server, which refuses when another device opened the thread again.

### Shared Sign-Ins

All devices share the tokens of a sign-in, and many refresh tokens work once. A device therefore asks the server for changes before it renews a token, and uses what another device renewed. Two devices that renew at the same moment can still end the sign-in. When two devices changed the same tool server, the tokens that last longer stay, whichever change wins.
