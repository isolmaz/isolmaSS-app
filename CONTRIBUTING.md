# Contributing

Bug reports and pull requests are welcome.

## Before you open an issue

- **Never attach real screenshots, Worker URLs, keys, `cloud-credentials.bin` or logs with private paths.** Use a demo window or crop.
- Security problems go privately to the address in [SECURITY.md](SECURITY.md), not to an issue.
- Include the version (at the end of Settings), Windows version, display scaling and monitor layout.

## Pull requests

1. Keep changes focused; match the surrounding code's naming, comments and idioms.
2. Run the local checks. Tests are **not** run on your machine; GitHub Actions runs them on every pull request:

   ```powershell
   powershell -ExecutionPolicy Bypass -File scripts\check.ps1
   ```

   Locally this is only `cargo fmt --check`, Clippy with warnings as errors (`cargo clippy --all-targets --locked -- -D warnings`) and `node --check cloudflare/worker.mjs`.

   CI (`.github/workflows/ci.yml`, on pushes to `main` and pull requests against any branch) runs small separate jobs: `fmt`, `clippy`, `worker`, a `build` job that uploads an unsigned `isolmass-<short sha>` artifact for reviewers, `installer` and `test`. A push to `main` runs the complete test suite. For a pull request `scripts/ci-test-plan.ps1` picks the `test` jobs from the changed files:

   - `src/<module>.rs` or `src/<module>/…` runs the `<module>::` tests and those of every module whose source refers to `crate::<module>`. Modules without tests get no job.
   - Any changed Rust source also runs `i18n::`, which scans all sources.
   - Changes to `Cargo.toml`, `Cargo.lock`, `.cargo/`, `build.rs`, `rust-toolchain.toml`, `resources/`, `src/main.rs`, the workflows or the plan script run the complete suite in one job (`all`). So does a change that selects more than half of the modules with tests.
   - Changes under `cloudflare/` run the `worker` job; a change to `cloudflare/worker.mjs` also runs the modules that embed it.

   The `installer` job compiles `installer.nsi` with the executable of the `build` job and runs `scripts/installer-test.ps1`, which installs, updates, repairs and uninstalls on the runner. Extend that script when you change the installer. The workflows must stay free of secrets, signing and release steps. They may build an installer only to test it, never as an artifact.

   Dependabot opens grouped weekly pull requests for crates, the Worker's development packages and the actions. A crate update also needs [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

   If a test fails in CI, re-run just that test locally by name:

   ```powershell
   cargo test --locked <test_name> -- --test-threads=1
   ```

3. Update the affected documentation in the same change: [README.md](README.md), [docs/GUIDE.md](docs/GUIDE.md), [docs/CLOUDFLARE.md](docs/CLOUDFLARE.md) or [SECURITY.md](SECURITY.md).
4. If the editor, toolbar, upload card, Settings or the Cloudflare window changes visibly, mention it so the README media can be re-recorded.
5. Changes to `cloudflare/worker.mjs` that alter behavior must raise `WORKER_VERSION` in both `cloudflare/worker.mjs` and `src/cloudflare_oauth.rs` (a test checks they match) so installed apps offer **Update Worker**.
6. New code keeps the 100% line coverage of the Release check. Put decisions, geometry, parsing and drawing in covered modules and test them headlessly (render into a memory DC, encode into a temp folder, talk to a loopback server). Only code that needs a live desktop, a real user or a live internet service goes into a glue file listed with a reason in `scripts/coverage-exclude.txt`. The gate counts every closure and every generic instantiation separately: a `.map_err(|e| …)` that never runs is a missed line.
7. Interface text is written in English inside `crate::i18n::t("…")` or `tf("… {} …", &[…])`, with the literal directly in the call; this includes error messages the user can see. Show dialogs through `ui::error`, `ui::info` and `ui::confirm` so their buttons follow the app language, and never branch on translated text. Add the Turkish translation to `src/i18n/tr.rs`; a test fails when a string is untranslated or a table entry is unused. To add a language, add a table module next to `tr.rs`, a `Language` and `LanguagePreference` variant in `src/i18n.rs`, and an entry in the Settings language list.

Stacked pull requests (each based on the previous one) are merged in order with a merge commit, not squash; delete the merged branch so the next pull request retargets. Fill in the pull request template.

Before every release the maintainer runs the **Release check** workflow (`.github/workflows/release-check.yml`: the full test suite and 100% line coverage, with the excluded files listed in `scripts/coverage-exclude.txt`, plus the Worker coverage). Releases and signing are done by the maintainer; see [DISTRIBUTION.md](DISTRIBUTION.md). Contributions are licensed under the [MIT License](LICENSE).
