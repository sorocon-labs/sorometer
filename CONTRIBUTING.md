# Contributing to sorometer

Thanks for helping! This project is deliberately structured so several people
can work in parallel with minimal merge conflicts.

Everyone taking part is expected to follow the
[Code of Conduct](CODE_OF_CONDUCT.md).

## Module ownership map

| module | paths | label | covers |
|--------|-------|-------|--------|
| 1. Scenario | `crates/sorometer-core/src/scenario.rs`, `args.rs` | `module:scenario` | scenario file format, `type:value` arguments |
| 2. Runner | `crates/sorometer-core/src/runner.rs`, `lib.rs` | `module:runner` | Soroban host setup, deploying, invoking, metering |
| 3. Report | `crates/sorometer-report/src/model.rs`, `render.rs` | `module:report` | report model, JSON format, table and Markdown output |
| 4. Budget | `crates/sorometer-report/src/budget.rs` | `module:budget` | network limit, budget and baseline checks |
| 5. CLI | `crates/sorometer-cli` | `module:cli` | commands, flags, exit codes |
| 6. Action | `action.yml` | `module:action` | the GitHub Action |
| 7. DevX | `.github/`, `docs/`, `examples/`, `book.toml` | `module:devx` | CI, docs site, examples |

The labeler applies the `module:*` label from the paths a PR touches (see
`.github/labeler.yml`), and each module has a page in
[`docs/modules/`](docs/modules).

Rules of the road:

- **Stay inside your module.** If an issue really needs two, say so in the PR.
- `sorometer-report` has **no Soroban dependency**, so it builds quickly and
  other tools can read reports with it. Keep it that way
  ([ADR-003](docs/adr/003-json-report.md)).
- `crates/sorometer-cli/src/main.rs` stays thin: it parses flags, calls the
  library crates and maps the result to an exit code. Logic belongs in a
  library crate.

## How a run works

```text
sorometer.toml -> Scenario -> runner (Soroban host) -> Report -> checks -> exit code
                                                          \-> table, Markdown, JSON
```

The runner deploys the contracts into a local Soroban host from
`soroban-sdk`, invokes each call and meters it
([ADR-001](docs/adr/001-measure-in-the-host.md)). Everything after that reads
the `Report`; budget and baseline checks never touch the host.

Three things are public, so changing them costs every user:

- **The JSON report.** People commit baselines and compare against them months
  later. A new field needs `#[serde(default)]`. Renaming or removing a field,
  or changing what a number means, bumps `Report::VERSION`.
- **The scenario file.** It rejects unknown keys so a typo fails loudly. A new
  key needs a default and an entry in
  [docs/configuration.md](docs/configuration.md).
- **Exit codes.** 0 passed, 1 a check failed, 2 sorometer could not run
  ([ADR-004](docs/adr/004-findings-and-exit-codes.md)).

Adding a metric = a `Metric` variant in `model.rs` (added to `METRICS`, with
arms in `name`, `value` and `limit`), the value filled in by the runner's
`measure()`, a header in `render.rs`, and a row in docs/configuration.md.
Budget files and baselines pick it up by name.

## Development

```sh
cargo build --workspace
cargo test --workspace
cargo fmt --all && cargo clippy --workspace --all-targets -- -D warnings
```

The tests need no network, WASM target or Stellar CLI: they use the Stellar
Asset Contract built into the Soroban host.

End-to-end check (what CI runs):

```sh
rustup target add wasm32v1-none
cargo install --locked stellar-cli
(cd examples && stellar contract build)
cargo run -p sorometer-cli -- run -c examples/sorometer.toml --budget examples/budget.toml
```

The dev container (`.devcontainer/`, also used by Codespaces) installs the
target, the Stellar CLI version CI uses and mdBook. When CI moves to a new
Stellar CLI, update `STELLAR_CLI_VERSION` in `.devcontainer/setup.sh` too.

## Changelog

Add a line under `[Unreleased]` in `CHANGELOG.md` for anything a user would
notice, in the `Added`, `Changed` or `Fixed` section. A change to the JSON
report format is always called out there. Commit titles follow
[Conventional Commits](https://www.conventionalcommits.org) with the module as
the scope: `feat(runner): ...`, `fix(scenario): ...`.

## Ground rules

- **Never invent Soroban/Stellar APIs.** Check the
  [official docs](https://developers.stellar.org) or docs.rs for
  [soroban-sdk](https://docs.rs/soroban-sdk); if unsure, mark it
  `// TODO(verify)` and say so in the PR.
- sorometer **measures in the Soroban host**; it never simulates on a network
  or reimplements the cost model.
- Tests must not need the network, and must not assert exact instruction
  counts: they change with every soroban-sdk release. Assert relationships
  instead ("a bigger transfer costs at least as much").
- Errors are typed and say which file, call or argument is wrong. Never
  `unwrap()` on user input.
- No new dependencies without a sentence in the PR on why.
- Report vulnerabilities privately as described in [SECURITY.md](SECURITY.md),
  never in a public issue.

## Picking up work

[ISSUES.md](ISSUES.md) lists scoped issues per module, tagged `trivial` /
`medium` / `high`. Comment on the GitHub issue to ask for it, then wait until
a maintainer assigns it to you before you start. Pull requests for an issue
that is not assigned to their author are closed without review. PRs should
include tests, update `docs/` when behaviour changes, and put `Closes #N` in
the description: GitHub closes the issue when the PR merges, and contributors
cannot close issues by hand.

New issues go through the bug report and feature request forms, which ask
for the module and apply its `module:*` label automatically. The PR template
has the checklist reviewers expect: tests, docs and a `CHANGELOG.md` entry
under `[Unreleased]`.

## Releasing

Maintainers: the release sequence (version bump, changelog cut, tagging) is
documented in [docs/modules/devx.md](docs/modules/devx.md#cut-a-release). The
release workflow refuses a tag that does not match `Cargo.toml`.

## License

By contributing you agree your contributions are licensed under
[Apache-2.0](LICENSE).
