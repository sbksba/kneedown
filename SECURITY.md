# Security policy

Kneedown is meant to be self-hosted. Write access (imports, live ingest, saving a live session) is protected by the `IMPORT_TOKEN` setting. Without it, the server is read-only.

Pit sharing (`/api/pit`) needs no token: anyone can open a room, so it is capped (500 rooms, 256 KB per update, 5 updates a second per room) and rooms are kept in memory only. Set `PIT_SHARE=off` if you do not want it.

When you deploy it:

- use a long random token (at least 16 characters, e.g. `openssl rand -hex 24`), and never commit it;
- serve it behind HTTPS (see [docs/DEPLOY.md](docs/DEPLOY.md)), since the token travels in a header or, for the WebSocket ingest, in the URL.

## Reporting a vulnerability

Please do not open a public issue. Use GitHub's private vulnerability reporting (the **Security** tab of the repository, then **Report a vulnerability**). You should get an answer within a week.
