# Contributing to ferrodo

Thanks for your interest! Bug reports, ideas and pull requests are welcome.

- **Bugs and small fixes:** open an issue or a pull request.
- **Larger changes or new features:** open an issue first to talk it through, so your time isn't
  spent on something that doesn't fit.
- **Security problems:** see [SECURITY.md](SECURITY.md); please don't open a public issue.

## Building

You need [Rust](https://rustup.rs/). The repository pins its toolchain in `rust-toolchain.toml`,
so `rustup` installs the right one on the first build; the minimum supported version is 1.89.

```sh
cargo build
cargo run -- --help
```

## Before opening a pull request

These are the checks CI runs:

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo +1.89 check --all-targets
cargo deny check        # needs cargo-deny: cargo install cargo-deny
```

- New behavior comes with tests; a bug fix comes with a test that fails without it.
- If you change commands, options or help texts, run `scripts/generate-docs.sh` and commit the
  updated man page and completions in `docs/generated/` (a test fails until you do).
- Commit messages follow [Conventional Commits](https://www.conventionalcommits.org/)
  (`feat: …`, `fix: …`, `docs: …`).

## License

By contributing, you agree that your contributions are dual licensed under MIT OR Apache-2.0, as
described in the [README](README.md#license).
