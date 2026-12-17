# Contributing to Kneedown

Thanks for your interest. Bug reports, real data samples (anonymised) and pull requests are welcome.

## Set up

```bash
rustup target add wasm32-unknown-unknown
cargo install --locked trunk
cargo run -p motogp-ingest -- demo          # synthetic data in motogp.db
(cd front && trunk serve)                   # web-app on :8080, proxies /api to :8000
IMPORT_TOKEN=a-long-local-secret-123 cargo run -p motogp-api
```

`pdftotext` (poppler-utils) is only needed to ingest real Analysis PDFs.

## Before you open a pull request

```bash
cargo fmt --all
cargo clippy --workspace --exclude motogp-front --all-targets -- -D warnings
cargo clippy -p motogp-front --target wasm32-unknown-unknown -- -D warnings
cargo test --workspace --exclude motogp-front
(cd front && trunk build --release)
```

`cargo test` also runs the **integration tests** in `crates/api/tests/`:
they start the real `motogp-api` binary and call it over HTTP.

For a change in the web-app, also run the **end-to-end tests** (Node.js
needed, see [e2e/README.md](e2e/README.md)):

```bash
cargo build -p motogp-api -p motogp-ingest
(cd e2e && npm ci && npx playwright install chromium && npx playwright test)
```

CI runs the same commands, and builds the Docker image.

## Conventions

- **Commits** follow [Conventional Commits](https://www.conventionalcommits.org/): `feat(core): …`, `fix(api): …`, `docs: …`, `ci: …`. The scope is the crate or folder (`core`, `store`, `ingest`, `api`, `front`, `site`, `docker`).
- **Code, comments and docs are in English.** User-facing strings go through the translation files, never inline.
- **`crates/core` stays free of I/O**, so it keeps compiling to `wasm32` and the track-day analysis keeps running in the browser.
- **Be honest about estimates.** When the map or a number is approximated, the UI and the docs say so.
- **Every circuit view keeps the 2D / ISO switch.** New views take the `map_view` prop and draw through `Proj`.
- **No team, rider, sponsor or series branding** in the app, the site or the demo data. Demo riders stay fictional (Rider A, Rider B…).
- Add a test with every parser or format change. Synthetic samples go in `examples/` or inline in the tests, never real personal data.

## Add a language

1. Copy `front/locales/en.json` to `front/locales/<code>.json` (lowercase code, e.g. `es`) and translate the values. Keep the keys and the `{name}` placeholders. A missing key falls back to English.
2. Add one line to `LANGS` in `front/src/i18n.rs`: `("es", "ES", include_str!("../locales/es.json"))`.
3. For the showcase site, add `site/i18n/<code>.js` and register it in `site/i18n/languages.js`.
4. Rebuild. The new button appears in the language picker.

## Add a circuit

Add a GeoJSON LineString to `circuits/`, starting on the finish line and going in the race direction, then list it in `circuits/index.json` (see [docs/IMPORT.md](docs/IMPORT.md)). Say where the layout comes from and under which license.

## Make a release

1. Set the new version once, in the root `Cargo.toml` (`[workspace.package] version`). Every crate, the API (`/api/config`), the front's footer and the service worker cache follow it. Run `cargo check --workspace` so `Cargo.lock` follows too.
2. In `CHANGELOG.md`, turn `[Unreleased]` into `[x.y.z] - date` above a new empty `[Unreleased]`, and update the compare links at the bottom.
3. Point the image tags in the docs (`docs/DEPLOY.md`, `docs/PITS.md`, `deploy/vps/.env.example`) and the examples in `.github/` at the new version.
4. Merge, then make a **signed** tag on `main`: `git tag -s vx.y.z -m "Kneedown x.y.z"`, and push it. The release workflow refuses a tag that differs from the version in `Cargo.toml`, then publishes the image and signs it with cosign (see [SECURITY.md](SECURITY.md#verify-a-release)).

To test the release workflow first, push a pre-release tag such as `vx.y.z-rc.1` on the release branch, once `Cargo.toml` says `x.y.z`. It publishes only the `x.y.z-rc.1` image tag, never `latest`.

### Sign commits and tags with SSH (one time)

```sh
git config --global gpg.format ssh
git config --global user.signingkey ~/.ssh/id_ed25519.pub
git config --global commit.gpgsign true
git config --global tag.gpgsign true
# to check signatures locally
echo "$(git config user.email) $(cat ~/.ssh/id_ed25519.pub)" >> ~/.ssh/allowed_signers
git config --global gpg.ssh.allowedSignersFile ~/.ssh/allowed_signers
```

- On GitHub, open **Settings > SSH and GPG keys > New SSH key**.
- Set **Key type** to **Signing Key** and paste the same public key.
- Check a commit with `git log --show-signature -1` and a tag with `git verify-tag vx.y.z`.

## License

By contributing, you agree that your contribution is licensed under the [AGPL-3.0-or-later](LICENSE), like the rest of the project.
