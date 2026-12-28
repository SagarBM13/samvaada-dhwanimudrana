# Contributing to SAMVIO

Thanks for helping make SAMVIO better. Bug reports, ideas and code are all welcome.

## Reporting a bug or asking for a feature

Open an [issue](https://github.com/SagarBM13/samvaada-dhwanimudrana/issues/new/choose) and pick the matching form. For a bug, say what you did, what you expected and what happened, and include your operating system and SAMVIO version (Settings shows it).

Security problems: please don't open a public issue. See [SECURITY.md](SECURITY.md).

## Building and running

The app lives in [`desktop/`](desktop). [`desktop/docs/setup.md`](desktop/docs/setup.md) covers the tools you need on macOS, Windows and Linux, and how to run the app in development.

## Checks to run before a pull request

From `desktop/`:

```sh
npm run lint          # type check
npm test              # frontend tests
cd src-tauri
cargo clippy --all --tests -- -D warnings
cargo test
```

CI runs the same checks on macOS, Windows and Linux for every pull request.

## Pull requests

- Branch from `master` and open the pull request against `master`.
- Keep each pull request to one change, and describe what it changes for people using the app.
- Use [Conventional Commit](https://www.conventionalcommits.org) titles, for example `fix(desktop): keep the last seconds of a recording`.
- Add or update tests for behaviour you change.
- By contributing, you agree that your contribution is licensed under the [MIT License](LICENSE).

## Principles

SAMVIO is privacy-first and local-first. Changes must keep recordings and transcripts on the user's computer unless the user chooses a cloud AI provider, and must not add tracking or analytics.

Please follow our [Code of Conduct](CODE_OF_CONDUCT.md).
