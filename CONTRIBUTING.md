# Contributing to SteuerWork

These rules apply to every contributor, human or AI. They are here because tax software that is confidently wrong does real harm.

## Scope of a change

- Work on one task at a time. Before starting, write down its acceptance criteria, the test command, its scope and any blocker.
- Make the smallest end-to-end change that meets the acceptance criteria, including tests and documentation. Then stop. Don't start the next task unprompted.
- If a task grows beyond one focused pull request, split it by rule, form field, screen or test.
- `main` must build and pass `cargo fmt --all --check`, `cargo clippy --all-targets -- -D warnings` and `cargo test` after every commit.
- Prefer deleting speculative code to maintaining unused abstractions. Add an abstraction only once there is a second concrete use for it. Plain traits at external gateways are enough.

## Never

- Invent official ELSTER/ERiC field IDs, data types, SDK constants, legal thresholds, citations, test results or coverage claims. If official material is missing, mark the task blocked and use an offline mock.
- Use real taxpayer data in code, fixtures, CI, issues or AI prompts. Only synthetic data belongs here.
- Transmit anything to the tax administration without explicit operator authorization, or through anything other than the official interfaces.
- Run unreviewed upstream scripts, or download proprietary material such as the ERiC SDK from unofficial sources. ERiC binaries must never be committed.
- Compute money with floating point. Clippy enforces `float_arithmetic = "deny"`.

## Architecture

- One Rust application (a modular monolith) with PostgreSQL and server-rendered HTML. No SPA, message broker, separate vector service or Python runtime. A separate worker process will isolate the native ERiC library once it is available.
- One instance can host several tenants (for example households or businesses); a single tenant is the default. Every tenant-owned table carries a `tenant_id`, data access goes through tenant-scoped functions, and PostgreSQL row-level security backs this up. Another tenant's data answers "not found", never "forbidden".
- It listens on localhost by default. Exposing it to a network requires authentication and TLS. Loopback is not a security boundary for browsers, so `Host` and `Origin` checks apply from the first page.
- **Tax functions are pure.** They take typed facts plus a rule snapshot for the tax period, and return typed results, structured issues and a trace: the facts, steps, rule IDs and sources used. They don't touch SQL, the network, an LLM or the system clock.
- Keep *unknown*, *zero* and *not applicable* distinct. Never fill a missing fact silently.
- Use one canonical, typed fact model, independent of forms and language. Locale must never change facts or results.
- Corrections create new revisions. Frozen revisions are immutable, and editing invalidates any earlier validation or authorization.

## User interface

- Build pages from the components and icons in [`docs/ui-components.md`](docs/ui-components.md), following its rules on when to use each. Don't give a page its own look for something the catalogue covers.
- A new component or icon gets its catalogue entry in the same change. A component used a second time becomes a shared template.

## Every tax rule needs

1. a stable rule ID, the applicable period and the jurisdiction
2. a source URL and a hash of the source snapshot
3. an original German explanation in [`knowledge/de-DE/`](knowledge/de-DE/)
4. explicit inputs and rounding
5. expected results that were derived **independently** and never produced by the code under test
6. tests at thresholds and for exceptions
7. a documented scope and an entry in [`coverage.toml`](coverage.toml)

The current consolidated text of a law is not necessarily the version that applies to a given tax year. Check transitional provisions.

## Reusing other projects

Before porting or depending on upstream code, record it in [`docs/upstream.md`](docs/upstream.md): URL, pinned commit, licence (SPDX, and per file where it differs), the exact module, retained notices, the decision and its known limitations. Upstream output is never legal ground truth. Project code is AGPL-3.0-only, and third-party notices must be preserved.

Every Rust dependency must pass `cargo deny --locked check`: no open advisory, a licence compatible with AGPL-3.0-only, crates.io as the source. An exception in [`deny.toml`](deny.toml) needs a written reason and the maintainer's approval.

## Language

- Development happens in English: code, identifiers, comments, commit messages, developer documentation, issues and pull requests. Files inside a language-specific folder, such as `knowledge/de-DE/`, are written in that folder's language, including their README.
- User-facing text is German first. It avoids personal pronouns wherever the sentence stays natural, using imperatives, nominal phrasing or impersonal constructions ("Diese Angabe fehlt noch.", "Betrag eingeben"). Where a pronoun is unavoidable, use the informal "du", never "Sie".
- Official German terms such as EÜR, Anlage N or Werbungskosten stay German, even in English text.

## Commits

Each commit should be small, self-contained and reviewable on its own, with a message that explains *why*.

Write each paragraph as one line, in commit messages as in Markdown files such as this one or the changelog. Don't wrap lines by hand; editors and viewers wrap them.

## Changelog

Every change that people running or using SteuerWork would notice gets an entry in [`CHANGELOG.md`](CHANGELOG.md) under `[Unreleased]`, in the same commit. Write it for them, not for developers: what changed for them, without internal names. Purely internal changes, such as refactoring, tests or CI, need no entry. Keep every line of the changelog to at most 200 characters; split a longer entry into several. A release renames `[Unreleased]` to its version and date (`## [1.2.0] - 2027-05-31`) and starts a new, empty `[Unreleased]` section.
