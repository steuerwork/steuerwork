# SteuerWork

**SteuerWork** ist eine selbst gehostete, quelloffene Arbeitsumgebung für deutsche Steuererklärungen. Verständliche Fragen führen durch die Angaben, jede Angabe wird nur einmal erfasst, und alle Berechnungen sind nachvollziehbar, mit Verweisen auf die Rechtsgrundlagen. Die Daten bleiben auf dem eigenen Rechner.

> **Status: frühe Entwicklung.** SteuerWork berechnet bisher nur den Gewinn einer einfachen Einnahmenüberschussrechnung, keine Steuern, und übermittelt nichts an die Finanzverwaltung. Es ist keine zertifizierte Steuersoftware und ersetzt keine steuerliche Beratung.

SteuerWork is a German-first, self-hosted tax preparation workbench under the AGPL. The rest of this README is in English for contributors.

## Goals

- **Explainable:** every result links back to the facts, steps, rule versions and legal sources that produced it. No AI is needed to read the explanation.
- **Exact:** money is counted in whole cents with checked integer arithmetic, and every rounding step is explicit. *Unknown* is never treated as *zero*.
- **Honest scope:** the program only supports a case after it has been verified. Anything it doesn't cover is blocked and explained, never guessed.
- **Local:** runs offline on your own machine and listens on localhost by default. No vendor account, no telemetry, no external fonts and no external AI. Your records stay yours and can be exported.
- **Official interfaces only:** submission to ELSTER, once available, will go through the official ERiC library. It will be opt-in and is provisioned separately. Until then SteuerWork produces workpapers to transfer by hand.

## First target

The first planned capability is a clearly labelled **offline preview of an EÜR workpaper** (Einnahmenüberschussrechnung) for tax year 2026. It covers one case: a German-resident freelancer who is an established *Kleinunternehmer* and has only simple, paid receipts and expenses. It does not cover assets, foreign transactions, special timing rules or regular VAT. It produces neither a complete income tax return nor any official submission.

[`coverage.toml`](coverage.toml) lists what is supported. A case that isn't listed there is not supported.

## Building

You need Rust. The exact toolchain is pinned in [`rust-toolchain.toml`](rust-toolchain.toml) and installs automatically with rustup.

```sh
cargo build
cargo run                     # prints version, licence and source link
cargo run -- serve            # web interface on http://127.0.0.1:8080/ (needs a database, see below)
cargo test                    # all tests
cargo test <name>             # tests whose name contains <name>
cargo fmt --all --check
cargo clippy --all-targets -- -D warnings
```

Neither the official ELSTER SDK nor any network access is needed to build or test.

Before adding or updating a dependency, run [cargo-deny](https://github.com/EmbarkStudios/cargo-deny) as CI does: `cargo deny --locked check`. It fails on RustSec advisories (fetching the advisory database is the one step that needs the network), on licences missing from the allow-list in [`deny.toml`](deny.toml) and on crates from anywhere but crates.io.

### Test database

Most tests need a PostgreSQL server (version 18 or newer). Each test creates its own database there, migrates it and drops it again. Point `DATABASE_URL` at a role that may create databases. A disposable server in a container is enough:

```sh
podman run -d --rm --name steuerwork-testdb -p 127.0.0.1:55432:5432 \
  -e POSTGRES_HOST_AUTH_METHOD=trust \
  -e POSTGRES_INITDB_ARGS='--locale-provider=builtin --builtin-locale=C.UTF-8' \
  docker.io/library/postgres:18-trixie
export DATABASE_URL=postgres://postgres@127.0.0.1:55432/postgres
cargo test
```

`docker` works the same way. This server accepts every local connection without a password, so keep only synthetic test data in it and stop it afterwards (`podman stop steuerwork-testdb`). CI runs the tests against PostgreSQL 18 and 19.

### Browser tests

Playwright checks the pages in Chromium, Firefox and WebKit: both themes, the theme switcher without JavaScript, keyboard use, automated accessibility checks with axe, reflow at 320 px, the locally served font, and that no request leaves the server's origin. These tests need Node.js, at the version in [`tests/e2e/.nvmrc`](tests/e2e/.nvmrc). Node.js is never needed to build or run SteuerWork.

The test server stores what the tests create, so give it a database of its own, for example on the test server above:

```sh
podman exec steuerwork-testdb createdb -U postgres steuerwork_e2e
export STEUERWORK_DATABASE_URL=postgres://postgres@127.0.0.1:55432/steuerwork_e2e
cd tests/e2e
npm ci --ignore-scripts
npx playwright install chromium firefox webkit   # add --with-deps on Debian or Ubuntu
npx playwright test                              # starts the server itself
```

Automated checks find some accessibility problems, but passing them is no proof of WCAG conformance.

### Page scripts

Every page works without JavaScript. A few small scripts add comfort, such as movable column lines, moving between cells with the arrow keys, and selecting, copying and pasting cells in the entry table. Their TypeScript source is in `ui/src/`, and the compiled JavaScript in `static/js/` is committed, so building SteuerWork needs no Node.js. After changing a script, compile it with Node.js at the version in [`ui/.nvmrc`](ui/.nvmrc) and commit both; CI checks that they match:

```sh
cd ui
npm ci --ignore-scripts
npm run build
```

### Running

`serve` needs a PostgreSQL database (18 or newer), named in `STEUERWORK_DATABASE_URL`. Its user owns the tables and needs to be a superuser or have `CREATEROLE` once: a migration creates the role `steuerwork_app`, which tenant queries switch to so that row-level security keeps every tenant's data apart. Without that privilege, create it beforehand: `CREATE ROLE steuerwork_app NOLOGIN; GRANT steuerwork_app TO <user>;`. It waits up to about two minutes for the database to answer and brings the schema up to date on start. A database already updated by a newer SteuerWork is refused, and left unchanged. An instance starts with one tenant („Bereich“ in the interface), created by the first migration; the first account owns it. An account can belong to several tenants and switches between them; tenants and further accounts can't be created through the interface yet.

SteuerWork always asks for a login, also on loopback. On the first start, while no account exists, `serve` prints a one-time setup code; the browser opens the setup page, which asks for it before creating the first account. The code changes with every start. `STEUERWORK_SETUP_CODE` sets a fixed one instead, for automated installs and the browser tests. A forgotten password is replaced with `steuerwork reset-password USERNAME`, which prints a new random one and ends that account's sessions.

### In containers

[`compose.yaml`](compose.yaml) builds the image from this checkout ([`Containerfile`](Containerfile)) and runs it with PostgreSQL 18. It works with Docker (Compose v2) and rootless Podman:

```sh
docker compose up --build --detach      # or: podman compose up --build --detach
# open http://localhost:8080/  (STEUERWORK_PORT=8081 selects another port)
docker compose logs app                 # shows the setup code on the first start
docker compose exec app /steuerwork reset-password erika   # a new password
docker compose down                     # keeps the data; add --volumes to delete it
```

The database container has no network at all. SteuerWork reaches it through a Unix socket in a volume that only the two containers share, so there is no database password. The app container runs read-only, without capabilities, as an unprivileged user. Its port is published on the host's loopback only.

This file is for development and trying things out. No image is published yet, and the deployment files for releases come later.

`podman compose` hands over to `docker-compose` or `podman-compose`, whichever is installed; `docker-compose` needs the Podman API socket (`systemctl --user start podman.socket`). Where rootless bridge networks fail with an nftables error from netavark, setting `firewall_driver = "none"` in the `[network]` section of `~/.config/containers/containers.conf` works around it.

### Network exposure

`serve` only accepts a loopback address (`--listen 127.0.0.1:PORT` or `[::1]:PORT`, or `STEUERWORK_LISTEN`). Without TLS, passwords and session cookies would cross the network in the clear, so nothing may be reachable from the network yet.

A container is the one exception: its own loopback is unreachable from the host, so with `STEUERWORK_IN_CONTAINER=true` it may also listen on all of its interfaces (`0.0.0.0:8080`). The host must then publish the port on its loopback only (`127.0.0.1:8080:8080`). If that host port differs from the one inside the container, set `STEUERWORK_PUBLIC_PORT` to it, because the server answers only requests addressed to `localhost`, `127.0.0.1` or `[::1]` with that port.

`steuerwork healthcheck` asks the running server's `/readyz` (the database answers) and exits with 0 or 1, for container health checks; `/healthz` only says the process is up.

## Repository layout

| Path | Contents |
|---|---|
| `src/` | The application: one binary for web and CLI |
| `templates/` | Askama page templates, compiled into the binary |
| `Containerfile`, `compose.yaml` | Container image and development Compose setup |
| `migrations/` | PostgreSQL schema migrations, forward-only and compiled into the binary |
| `static/` | CSS, compiled scripts and other browser assets, compiled into the binary and served from the application origin |
| `ui/` | TypeScript source of the page scripts and their build; only the output in `static/js/` is served |
| `tests/` | Integration tests; `tests/e2e/` holds the Playwright browser tests |
| `rules/` | Reviewed tax parameters with their legal sources, by year |
| `knowledge/de-DE/` | Original German help articles |
| `mappings/` | Officially verified form and field mappings (only verified ones) |
| `fixtures/` | Synthetic test cases with independently derived expected results |
| `docs/` | Project documentation, including the upstream reuse register |
| `coverage.toml` | Register of supported capabilities |
| `CHANGELOG.md` | User-readable record of changes, by release |

## Contributing

Read [`CONTRIBUTING.md`](CONTRIBUTING.md) first. It lists the rules for anyone changing the code, human or AI. The most important ones: use synthetic data only, never invent official field IDs or legal values, and keep each change small, tested and buildable.

## Licence

Copyright the SteuerWork contributors. SteuerWork is licensed under the [GNU Affero General Public License v3.0 only](LICENSE). If you run a modified version for others over a network, you must offer them its source code.

Third-party sources and data carry their own terms; see [`SOURCE-LICENSES.md`](SOURCE-LICENSES.md) and [`docs/upstream.md`](docs/upstream.md). ELSTER and ERiC belong to the German tax administration. SteuerWork is an independent project and has no affiliation with them.
