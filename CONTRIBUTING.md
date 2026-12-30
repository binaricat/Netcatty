# Contributing to Netcatty

Thank you for your interest in contributing to Netcatty — an AI-powered SSH client, SFTP browser, and terminal manager built with Rust and GPUI.

Please read this guide before submitting issues or pull requests.

## Code of Conduct

This project follows the [Contributor Covenant Code of Conduct](./CODE_OF_CONDUCT.md). By participating, you agree to uphold this standard.

## Ways to Contribute

- Report bugs via [GitHub Issues](https://github.com/binaricat/Netcatty/issues)
- Suggest features or improvements
- Fix bugs or implement features listed in Issues
- Improve documentation

## Reporting Issues

Issues that do not follow the required format are closed automatically by the
issue-format bot.

- **Title prefix (required):** start with `[Bug]`, `[Feature]`, or `[Other]`,
  then a short summary of at least 4 characters.
  Example: `[Bug] SFTP upload fails on Windows`
- **Template (required):** open from
  [New Issue](https://github.com/binaricat/Netcatty/issues/new/choose) and pick
  **Bug Report** or **Feature Request**. Fill every required field. Blank
  issues are disabled (`blank_issues_enabled: false`).
- **Templates live in**
  [`.github/ISSUE_TEMPLATE/`](https://github.com/binaricat/Netcatty/tree/main/.github/ISSUE_TEMPLATE).
- Questions and open-ended discussion belong in
  [GitHub Discussions](https://github.com/binaricat/Netcatty/discussions), not Issues.

If you open an issue via the API or `gh`, you must still use a valid title
prefix and a body that matches the Bug Report or Feature Request template
structure (required headings such as "Steps to reproduce" or
"Problem / pain point").

## Development Setup

Use Rust 1.100.1, CMake, Python 3.11+ and Node.js 24+. See [native packaging](docs/native-packaging.md) for platform dependencies.

```bash
rustup toolchain install 1.100.1 --profile minimal
npm ci
cargo +1.100.1 run --locked -p netcatty-gpui --bin netcatty-gpui
```

## Build and test

Ordinary Cargo commands reuse local compilation after edits. See
[local development](docs/local-cargo-development.md) for isolated builds.
Set `CARGO_BUILD_WARNINGS=deny` to reproduce the CI warning policy locally.
Fix new diagnostics at their source. Keep platform-specific code on the
platforms that use it and test fixtures in tests.

```bash
cargo +1.100.1 check --locked -p netcatty-gpui --bin netcatty-gpui
cargo +1.100.1 test --locked -p netcatty-sftp-core -p netcatty-upload-plan
npm test
```

## Pull Request Process

1. Fork the repository.
2. Create a feature branch:
   ```bash
   git checkout -b feature/your-feature-name
   ```
3. Make your changes, following the existing project style.
4. Commit with a clear message:
   ```bash
   git commit -m 'feat: add amazing feature'
   ```
5. Push the branch and open a Pull Request against `main`. Use the checklist in
   [`.github/PULL_REQUEST_TEMPLATE.md`](https://github.com/binaricat/Netcatty/blob/main/.github/PULL_REQUEST_TEMPLATE.md).
6. Run the relevant Rust and plugin tests. Include platform coverage in the PR.
7. Run `npm run generate:plugin-contract` after plugin contract changes.
8. Ensure all CI checks pass before requesting review.

## Commit Message Convention

We recommend following [Conventional Commits](https://www.conventionalcommits.org/):

- `feat:` — new feature
- `fix:` — bug fix
- `docs:` — documentation only
- `refactor:` — code change without feature or fix
- `chore:` — build process or tooling changes

## Architecture & Coding Guidelines

Netcatty is organized around three layers:

- Domain logic in `domain/`
- Application state in `application/state/`
- UI components in `components/`

Keep side effects in application or infrastructure code, avoid direct
`localStorage` or network calls from components, and update relevant
documentation when behavior changes.

## License

By contributing, you agree that your contributions will be licensed under the [GPL-3.0 License](./LICENSE).
