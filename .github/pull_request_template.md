## What and why

<!-- What this changes, and the problem it solves. Link the issue: "Closes #12". -->

## How it was checked

- [ ] `cargo fmt --all` and both `cargo clippy` runs are clean
- [ ] `cargo test --workspace --exclude motogp-front` passes
- [ ] `trunk build --release` in `front/` succeeds
- [ ] Tested in the browser (say which views), with screenshots for visual changes

## Checklist

- [ ] New user-facing strings are in `front/locales/en.json` and `fr.json`
- [ ] Circuit views keep the 2D / ISO switch
- [ ] Docs and `CHANGELOG.md` updated if behaviour changed
- [ ] No real personal data or branding in samples and screenshots
