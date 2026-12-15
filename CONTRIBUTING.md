# Contributing

## Development

Requires Rust (edition 2024) and libalpm (`pacman`).

Run checks before opening a pull request:

```bash
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
WAKA_GEN_DIR=target/assets cargo build --release --locked
```

## Guidelines

- Put integration and unit tests in `tests/`.
- Avoid `.unwrap()` and `.expect()` in `src/`, especially inside libalpm
  callbacks.
- Sanitize all package metadata before printing to the terminal.
- Keep commits focused and use conventional prefixes (`feat:`, `fix:`, `docs:`,
  `test:`, `ci:`, `chore:`).
- Verify terminal output at 80, 120, and 200 columns for any UI change, and
  confirm piped output emits no ANSI escape sequences.
