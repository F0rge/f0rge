# Rust projects in Nx

This is shared build/test groundwork for the accepted Rust stack. Today it
covers the Firstout backend with its generated-tables crate, and the shared
verified-identity and error crates under `libs/rust/`.

## Run the checks

The repository pins Rust 1.95.0 with rustfmt and clippy in
[`rust-toolchain.toml`](../../rust-toolchain.toml). This is the initial tested
pin, not a claim to use the newest Rust release. Rustup honors the repository
override; installing this toolchain does not change a user's global default.

```sh
rustup toolchain install 1.95.0 --profile minimal --component rustfmt --component clippy
npx nx run f0rge-rust-checks:test
node .github/rust/guard.mjs
```

The uncached tooling target tests registration and runs real Cargo/Nx commands
against disposable, dependency-free fixtures. Failures are intentional negative
test cases, not production changes. Fixtures use no real app data. The source
guard lives in [guard.mjs](guard.mjs), and all Rust target commands use
[run-target.mjs](run-target.mjs).

CI's Rust job runs only when a Rust project is affected. It validates all
registered Rust projects with the guard, then runs one `nx affected` line. This
fixture suite is the `test` target of `f0rge-rust-checks` (tagged
`platform:rust`), so it runs when `.github/rust/**` changes. The static part of
the guard runs on every change, in the `plan` job. A failed or cancelled Rust
job fails the `merge-gate` check.

## Register a future crate

First resolve the exact paths through the agent manifest. A newly classified
Cargo manifest does not classify every Rust source file or approve a new app.
App crates still follow the accepted Actix/Diesel/PostgreSQL architecture;
shared crates contain small plumbing, with business rules/models kept app-local.
On toolchain 1.95, a crate using async Diesel needs `CARGO_INCREMENTAL=0` in the
CI Rust job; incremental builds hit an internal compiler error on its closures.

1. Put the package under `apps/` or `libs/`, with a sibling `project.json`, a
   unique Nx name, `platform:rust` and its existing `scope:` tag. Both tags and
   required target wiring are checked. A stray Rust tag without Cargo is also
   rejected. Existing Node/Python project checks still apply.
2. Use the fixed targets shown below. Keep their commands, inputs, outputs and
   cache setting exact; do not add command/cwd/env/configuration overrides.
3. Generate and commit the applicable Cargo lockfile. Standalone packages may
   own a lockfile; a root virtual Cargo workspace shares its root lockfile. An
   app package can also be the root of its own workspace (`[workspace]` in its
   `Cargo.toml`) with helper crates in folders below it: they share its lockfile
   and are registered like any other crate. `apps/firstout/backend` does this.
   This foundation does not choose a production workspace layout in advance.
   Nested virtual workspace-only manifests are not supported by the initial
   registration contract; expand and test that contract before adopting them.
4. Declare every local Cargo dependency as an exact Nx `implicitDependencies`
   project name, including development and target-specific path dependencies.
   The full guard compares Cargo metadata with those declarations. Names must
   be explicit, unique and unnegated so dependency changes can reach consumers.
5. Verify a real source change affects the consuming project, a lock/toolchain
   change reaches the Rust tasks, and failed format/lint/test/build is rejected.

Registration example only (replace the crate path, name and scope):

```json
{
  "name": "example-api",
  "tags": ["platform:rust", "scope:example"],
  "implicitDependencies": [],
  "targets": {
    "format-check": {
      "executor": "nx:run-commands",
      "cache": false,
      "inputs": ["rust", "^rust"],
      "outputs": [],
      "options": {"command": "node .github/rust/run-target.mjs format-check apps/example/backend"}
    },
    "lint": {
      "executor": "nx:run-commands",
      "cache": false,
      "inputs": ["rust", "^rust"],
      "outputs": [],
      "options": {"command": "node .github/rust/run-target.mjs lint apps/example/backend"}
    },
    "test": {
      "executor": "nx:run-commands",
      "cache": false,
      "inputs": ["rust", "^rust"],
      "outputs": [],
      "options": {"command": "node .github/rust/run-target.mjs test apps/example/backend"}
    },
    "build": {
      "executor": "nx:run-commands",
      "cache": false,
      "inputs": ["rust", "^rust"],
      "outputs": [],
      "options": {"command": "node .github/rust/run-target.mjs build apps/example/backend"}
    }
  }
}
```

Cargo metadata discovers packages, workspace roots and local dependencies. Its
`--no-deps --locked` mode is not proof that a lockfile is current. Actual Cargo
lint/test/build commands use `--locked` and must reject inconsistent locks; the
fixture suite checks that behavior through Nx.

## Inputs, intermediate files and limits

The named `rust` input in [`nx.json`](../../nx.json) includes crate source and
tests, Cargo manifests/locks, toolchain/configuration and the shared runner.
`^rust` covers declared dependency inputs. The runner starts Cargo in the crate's
folder, so a crate's own `.cargo/config.toml` counts. Cargo metadata/configuration changes
are intentionally conservative and may select more Rust projects than the
minimal set. Project-local named-input overrides must not hide these inputs.

Initial Rust targets have Nx caching disabled: restoring native outputs across
toolchains/hosts/targets has not been proven. `nx affected` still selects projects
and Cargo still manages local incremental work under ignored `target/nx/`.
A future cache change needs tested output restoration and environment/target
fingerprints; changing a flag is not sufficient evidence. Existing Python and
TypeScript caching is unchanged.

This gate is build/test plumbing, not a complete architecture/security checker.
It does not prove Actix/Diesel adoption, database isolation, generated API
contracts, Primer UI, ARM64 runtime correctness or release compliance. Gate changes still require independent review. No production artifact is
published or promoted, and no provider credential is used.

Before app adoption, complete its approved brief.
Every PR body uses the [`pr` skill](../../.agents/skills/pr/SKILL.md), including
its ADR Check for the touched domains, with actual gaps. Release authorization follows P-006;
review and automatic squash merging follow P-005.
