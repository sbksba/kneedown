# Security policy

Kneedown is meant to be self-hosted. Write access (imports, live ingest, saving a live session) is protected by the `IMPORT_TOKEN` setting. Without it, the server is read-only.

Pit sharing (`/api/pit`) needs no token: anyone can open a room, so it is capped (500 rooms, 256 KB per update, 5 updates a second per room) and rooms are kept in memory only. Session links for friends (`/api/share`) need no token either: at most 500 links, 256 KB each, kept 7 days in memory. The server checks that each one is a Kneedown shared session. Set `PIT_SHARE=off` if you do not want it.

When you deploy it:

- use a long random token (at least 16 characters, e.g. `openssl rand -hex 24`), and never commit it;
- serve it behind HTTPS (see [docs/DEPLOY.md](docs/DEPLOY.md)), since the token travels in a header or, for the WebSocket ingest, in the URL.

## Verify a release

From v0.5.0, every release is signed.

```mermaid
sequenceDiagram
    participant M as Maintainer
    participant G as GitHub Actions
    participant R as ghcr.io
    participant S as Sigstore
    participant U as You
    M->>G: push SSH-signed tag v0.5.0
    G->>R: push image
    G->>S: ask a short-lived certificate (OIDC token)
    G->>R: push cosign signature of the image digest
    U->>R: cosign verify
    R-->>U: signature + certificate
    U->>U: check workflow identity and issuer
```

- **Container image**: the release workflow signs the image digest with [cosign](https://docs.sigstore.dev/) in keyless mode. There is no private key to steal. The certificate names the workflow and the tag that built the image. The signature is recorded in the public Rekor log.
- **Tags and commits**: the maintainer signs tags and commits with an SSH key. GitHub shows **Verified** next to them. Merge commits made on GitHub are signed by GitHub.

To verify an image, install cosign, then run:

```sh
cosign verify ghcr.io/sbksba/kneedown:0.5.0 \
  --certificate-identity https://github.com/sbksba/kneedown/.github/workflows/release.yml@refs/tags/v0.5.0 \
  --certificate-oidc-issuer https://token.actions.githubusercontent.com
```

- Replace `0.5.0` (two times) with the version you run.
- The command prints the signature as JSON and ends with exit code 0 when it is valid.
- Any other output means: do not run this image, and report it (see below).
- Releases up to v0.4.0 are not signed.

## Reporting a vulnerability

Please do not open a public issue. Use GitHub's private vulnerability reporting (the **Security** tab of the repository, then **Report a vulnerability**). You should get an answer within a week.
