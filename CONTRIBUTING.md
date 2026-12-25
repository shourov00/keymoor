# Contributing

## Something does not work

[Open an issue](https://github.com/shourov00/kodescape-shell/issues) and say what you did, what you expected and what happened, with the version (Settings, About), your system, and what the server runs. **Leave out addresses, names, keys and passwords.** For anything that weakens security, see [SECURITY.md](SECURITY.md).

## A change

For anything larger than a small fix, open an issue first so that we agree on it before you spend time.

1. Branch from `main`: `feature/…`, `fix/…`, `docs/…`, in lowercase with hyphens.
2. Build and test as in [Building](docs/Building.md). A change in behaviour needs a test.
3. Open a pull request that says what changes, why, and how you checked it.

A few habits of this code:

- It is formatted by hand. Do not run `cargo fmt` or another formatter over it.
- Comments only where the reason is not obvious: a hidden limit, a workaround, an order that matters. Not what the code does.
- Colours and sizes come from `design/tokens.json`. Do not edit the files that say they are made from it.
- No keys, IDs or addresses of your own. `Local.xcconfig` and `.env.local` are there for them.

By sending a change you agree that it is published under the [Apache License 2.0](LICENSE).
