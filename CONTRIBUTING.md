# Contributing

Bug reports, measurements and code are welcome.

**Please read [LEGAL.md](LEGAL.md) first.** The short version:

- Do not add files of the original game, also not in tests or screenshots.
- Do not add levels made by other people.
- Do not copy code from the game, decompilations or remakes with another
  license. If you have worked with decompiled code of the game, please do not
  send changes to the part you have seen.
- New dependencies need a permissive license. CI checks this.

Before a pull request:

```sh
cargo fmt
cargo clippy --workspace --all-targets -- -D warnings
cargo test --release --workspace
```

The tests in `crates/render` need a GPU driver. Changes to the game rules should
keep the bot able to beat the main levels it beats now. If you own the game, run
the example `solve` on its level files.

By contributing you agree that your work is published under the MIT license.
