> Canonical decisions: [`docs/adr/README.md`](../../docs/adr/README.md). Journal follows [P-065](../../docs/adr/frontend.md#p-065) for Apple-platform apps: SwiftUI, local SQLite, Primer through its design tokens, no Host and no CD. Follow [P-005](../../docs/adr/governance.md#p-005) for review/automatic squash merging.

# apps/journal

Personal macOS app that photographs a handwritten bullet journal, has two model readers transcribe each page, and highlights the words they disagree on for review. Everything stays on the Mac: a SQLite database plus photos in the app's folder. Spec: [`docs/brief.md`](docs/brief.md).

## Commands

`xcode-select` points at CommandLineTools, so prefix SwiftPM commands with the full Xcode toolchain. Run from `apps/journal`:

```bash
export DEVELOPER_DIR=/Applications/Xcode.app/Contents/Developer
swift build                  # debug build
swift test                   # JournalCoreTests
swift run Journal            # launch the app from the build
```

Nx project `journal` (`platform:swift`, `scope:journal`); CI runs its Swift jobs on a macOS runner. `scripts/bundle.sh` wraps the executable into `Journal.app`.

## Layout

- `Package.swift`: plain SwiftPM, no Xcode project. Targets `JournalCore`, `Journal`, `JournalCoreTests`.
- `Sources/JournalCore/`: pure core (parsing, disagreement diff, date rules, glossary, day assembly).
  - `Store/`: SQLite store, schema and migrations.
  - `Readers/`: Ollama, OpenRouter, Codex and Claude CLI adapters, Keychain access, Vision word boxes.
- `Sources/Journal/`: SwiftUI app.
- `Tests/JournalCoreTests/`: core tests with synthetic fixtures, recorded responses and a stub CLI.

Route changed paths with `node scripts/agents/agents.mjs route <path>`.

## Hard rules

- Never commit journal photos, page crops, transcripts, the SQLite database or any real journal content. Sample pages stay on Leo's Mac.
- No EY client or colleague names anywhere. Fixtures and examples are synthetic, with invented names.
- Secrets (OpenRouter and Claude API keys) live only in the macOS Keychain: never in files, defaults, logs or the database. CLI sign-ins stay with the CLI.
- Apple frameworks (SwiftUI, SQLite3, Vision, Security, AVFoundation) before third-party dependencies. Adding a package needs a stated reason.
