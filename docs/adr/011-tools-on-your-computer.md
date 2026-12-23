# ADR-011: Tool Servers on the User's Computer

## Status

Accepted, 2026-12-22 (issue #19). [ADR-014](./014-plugins-on-your-device.md) uses the same link for plugins on any device.

## Context

Many MCP servers are programs that speak stdio. Copilot could run them only on its own server ([ADR-005](./005-copilot-architecture.md#built-in-stdio-servers)), for administrators, away from the files and apps of the person who asks. The Linux app is a web page in a shell that could start nothing. A turn runs on the server, and may go on after the page that started it closes.

## Decision

- **The program runs in the app, the turn stays on the server.** The Linux app keeps one event stream open (`GET /api/devices/link`) and posts replies (`POST /api/devices/links/{id}/replies`). The server's MCP client speaks through them as through a pipe, so tool lists, approvals, limits, reviews, and errors are the ones every tool server has. The app knows nothing about MCP: it passes lines.
- **The server never names a program.** A `device` tool server holds the computer's name and nothing else. The command, its arguments, and its variables are in a file on that computer, readable by its owner only, and are never sent. The server can ask for "the program of this tool server" and for nothing more.
- **The user allows each program in a dialog of the app itself.** The dialog comes from the app's Rust code and shows the whole command and its variables, so neither a page that misbehaves nor a model can add one unseen. A variable can turn a harmless command into another one (`NODE_OPTIONS`, `PATH`), so only the values of secrets are left out. Hidden characters show as escapes, and what does not fit is refused.
- **Every user may add their own, and nobody can share one.** It runs with its owner's rights on their computer, so it needs neither the administrator role nor `MCP_STDIO_ENABLED`, and another user's chat must never reach it.
- **It works from every client while the computer is there.** The user's phone or browser can use the tools while the app is open and signed in on the computer. Otherwise the chat goes on without them, and a test says that the computer is not connected.
- **A program lives as long as its session.** It starts for a turn or a test and ends with it, when the link drops, when the page loads again, and when the app quits, together with what it started.
- **Android runs none.** An Android app may not execute files it did not ship with, and has no `npx`, `uvx`, Node.js, or Python. A phone uses the programs of a computer, or a remote server.

## Consequences

- The program runs as the user, in their home folder, with their environment. There is no sandbox: the dialog says so, and the approval of each call stays on by default.
- Whoever controls the Copilot server can send any message to a program the user allowed there. The user trusts that server with these programs, as they do with their chats.
- A schedule that needs these tools works only while the computer is on with the app open.
- The variables are stored in plain text on the computer, as in the configuration files of other MCP clients.
- Two processes of the server would not see each other's links. Copilot runs as one ([ADR-005](./005-copilot-architecture.md)).

## Alternatives Considered

| Alternative | Why rejected |
| --- | --- |
| The app answers tool calls itself, outside the server's MCP client | Repeats tool lists, limits, and errors in the app |
| Storing the program on the server | A stolen account or server could then choose what runs on the computer |
| A WebSocket | A second protocol to authenticate and proxy, where the event stream already works |
| A general shell or process plugin in the page | The page could start anything |
| A program inside the Android app | Would need a runtime shipped in the app, for few servers that would run on a phone |
