> Canonical decisions: [`docs/adr/README.md`](../../docs/adr/README.md). Nib follows [P-065](../../docs/adr/frontend.md#p-065) for Apple-platform apps: SwiftUI, local SQLite, Primer through its design tokens, no Host and no CD. Follow [P-005](../../docs/adr/governance.md#p-005) for review/automatic squash merging.

# apps/nib

Nib is a personal macOS app that photographs a handwritten bullet journal, has two model readers transcribe each page, and highlights the words they disagree on for review. Everything stays on the Mac: a SQLite database plus photos in the app's folder. Spec: [`docs/brief.md`](docs/brief.md).

## Commands

Run from `apps/nib`, or call `apps/nib/scripts/swift.sh` from any directory. It uses the full Xcode toolchain when `DEVELOPER_DIR` is unset, because `xcode-select` points at CommandLineTools, which lack the Testing module.

```bash
scripts/swift.sh build       # debug build
scripts/swift.sh test        # NibCoreTests
nx run nib:install           # build and install ~/Applications/Nib.app
nx run nib:run               # install, then open it
```

Run `npx nx run nib:install` once, and again after pulling changes; then open Nib from Raycast, Spotlight or Launchpad.

Nx project `nib` (`platform:swift`, `scope:nib`); CI runs `scripts/swift.sh` build, test and bundle on a macOS runner. `scripts/bundle.sh` wraps the executable into `build/Nib.app`: bundle id and Keychain service `com.f0rge.nib`, data folder `~/Library/Application Support/Nib`, launch arguments `-NibLibrary`, `-NibImport`, `-NibDemo` and `-NibSnapshot`.

## Auth and data

- Auth mode: none ([P-035](../../docs/adr/security.md#p-035)). One macOS user; the journal is protected by the OS account and FileVault.
- Cloud readers: when Anthropic, OpenAI or OpenRouter is chosen as a reader, page images go to that provider. With Prepare with AI on, the main reader also gets each page it prepares: on import (even with Read on import off), and when Leo prepares again or adjusts a split; up to two images per round (the prepared page, and its crop at 1200 px with the outline drawn). OpenRouter requests deny data collection. For the Claude and ChatGPT subscriptions, Leo should keep model training off in his account settings.

## Layout

- `Package.swift`: plain SwiftPM, no Xcode project. Targets `NibCore`, `Nib`, `NibCoreTests`.
- `Sources/NibCore/`: pure core (parsing, disagreement diff, date rules, glossary, day assembly).
  - `Store/`: SQLite store, schema and migrations.
  - `Readers/`: Ollama, OpenRouter, Codex and Claude CLI adapters, Keychain access, word boxes from a local grounding model (`WordLocator`).
  - `Prep/`: preparing a page before it is read: the page tools and their rendering (`PrepImaging`), the automatic outline and the AI rounds (`Preparer`), and the stored result (`PagePrep`).
- `Sources/Nib/`: SwiftUI app.
- `Tests/NibCoreTests/`: core tests with synthetic fixtures, recorded responses and a stub CLI.
- `Resources/AppIcon.icon`: Icon Composer document (open it in Xcode's Icon Composer); `scripts/bundle.sh` compiles it with `actool`.

Route changed paths with `node scripts/agents/agents.mjs route <path>`.

## Hard rules

- Never commit journal photos, page crops, transcripts, the SQLite database or any real journal content. Sample pages stay on Leo's Mac.
- Never paste transcript text, journal photos or OCR output into PRs, issues, commit messages or agent memory.
- No EY client or colleague names anywhere. Fixtures and examples are synthetic, with invented names.
- Secrets (OpenRouter and Claude API keys) live only in the macOS Keychain: never in files, defaults, logs or the database. CLI sign-ins stay with the CLI.
- Apple frameworks (SwiftUI, SQLite3, Vision, Security, AVFoundation) before third-party dependencies. Adding a package needs a stated reason.
