# Threat model

Update this file whenever a trust boundary changes: a new network listener, identity provider, worker process or import format.

## Current state

SteuerWork has two trust boundaries so far: the HTTP server started by `steuerwork serve`, and its connection to PostgreSQL. It has no accounts and makes no outbound connections except to the configured database. Pages and assets are compiled into the binary. The only cookie, `theme`, holds the colour theme (`system`, `light` or `dark`) and nothing else; unknown values fall back to `system`.

The database holds tax cases and their interview answers. Each belongs to a tenant; in single-tenant mode, the only mode so far, the server refuses to start unless exactly one tenant exists, so it never guesses whose data a request concerns. Queries for tenant data take a tenant identifier that only the storage module can create.

## Database connection

| Threat | Mitigation | Test |
|---|---|---|
| Whoever can connect to the database reads and changes all data. | In `compose.yaml` the database container has no network and no TCP listener (`listen_addresses=''`). SteuerWork connects through a Unix socket in a volume that only the database and app containers mount, without a password: access to the socket is the credential, so no password can leak or remain at a default. The connection URL comes from `STEUERWORK_DATABASE_URL`, never from a command-line argument, which other local users could read from the process list. Still open: the app connects as the database superuser; a separate, less privileged role and row-level security arrive with accounts. Not yet verified on SELinux hosts. | `tests/container.rs` (pinning), manual Compose runs |
| Database errors leak data into logs. | Only the error message is logged; PostgreSQL puts row values into the error detail, which is left out. Pages show a generic error. | none yet |
| Request input changes queries. | Every query uses bound parameters; no SQL is built from text. | review |
| Data of one tenant shows up for another. | Every tenant-owned table has a non-null `tenant_id` that starts its primary key, and every query filters on it. | `tests/persistence.rs` |
| A request names a case of another tenant by its ID in the URL. | Case IDs are random UUIDs, but they are not secrets: every lookup filters on the tenant as well, and a case of another tenant answers 404, exactly like one that doesn't exist. Answers reference their case through a foreign key that includes `tenant_id`, so they cannot be attached to another tenant's case. | `tests/web_interview.rs`, `tests/persistence.rs` |
| A request names an entry of another case or tenant, or a form supplies a chosen entry ID. | Entries are looked up by tenant, case and ID together, so another case's or tenant's entry answers 404. The ID of a new entry comes from a hidden form field, as the server handed it out, so a resent form stores nothing twice; an ID that already exists, in any case of the tenant, is never overwritten or moved, and the primary key and foreign keys include `tenant_id`, so a chosen ID cannot reach into another tenant. Entry versions are never updated or deleted (a trigger refuses it). | `tests/web_entries.rs`, `tests/entries.rs` |

## Web server on loopback

**Assets.** The tax cases of the tenant. Later, all tax data of every tenant.

**Who can reach it.** The server refuses to start on any address other than loopback (`127.0.0.1`, `[::1]`), so other machines can't connect. Loopback still doesn't make it private:

| Threat | Mitigation | Test |
|---|---|---|
| Another website in the user's browser sends requests to `127.0.0.1` (cross-site request forgery). | State-changing methods need `Sec-Fetch-Site: same-origin` or, from browsers that don't send it, an `Origin` of this instance. Anything else gets 403. CSRF tokens follow once sessions exist. | `tests/web_security.rs` |
| DNS rebinding: a foreign host name resolves to `127.0.0.1`, which makes the attacker's page same-origin with the server from the browser's point of view. | Only `Host` values naming this instance (`localhost`, `127.0.0.1`, `[::1]` with the listening port) get an answer; everything else gets 400. | `tests/web_security.rs` |
| Framing (clickjacking), content sniffing, injected scripts or styles, and resources loaded from elsewhere. | `Content-Security-Policy` with `default-src 'self'`, no inline code, `frame-ancestors 'none'`, `form-action 'self'`, `base-uri 'none'` and `object-src 'none'`. Also `X-Content-Type-Options: nosniff`, `Referrer-Policy: no-referrer`, `Cross-Origin-Opener-Policy` and `Cross-Origin-Resource-Policy` set to `same-origin`, and a `Permissions-Policy` that denies unused features. Templates escape all output. | `tests/web_security.rs` |
| Pasted text or an uploaded file exhausts memory or time, or carries markup or formulas. | The import page accepts only a `multipart/form-data` body of at most one 10 MiB file, the base64 copy of the file it replaces (about 13.4 MiB), the 1 MiB text limit and 64 KiB for the settings; a larger body is refused before it is read in full, and a text field that isn't UTF-8 refuses the request. A whole request is held in memory while it is read. The text is then read with fixed limits on bytes, rows, columns and characters per cell, in time linear in its length, and NUL is refused. Cells are only ever text: nothing is evaluated, formula-like cells are refused as amounts and dates, and every cell shown again is escaped by the templates. The preview stores nothing. | `tests/web_import.rs`, `src/import/table.rs` |
| An uploaded file is something other than a CSV file, is stored or served, or its name misleads. | The file is decoded in the character set the user chose, never guessed; bytes that don't fit it, UTF-16 and spreadsheet documents (ZIP or OLE signature) are refused. The file is never written to disk or kept between requests: it travels back with the page as base64 in a hidden field, and a copy that isn't valid base64 or exceeds the file limit refuses the request. Only its name and a SHA-256 of its bytes are stored with the batch; the name keeps its last path component without control or bidirectional formatting characters, is never used as a path, and is escaped when shown. | `tests/web_import.rs`, `tests/imports.rs`, `src/import/file.rs` |
| An import is stored twice, stored half, or stores something other than what the preview showed. | Payments are stored only with the batch id handed out with the form; a batch id that exists is not stored again, and one of another case is refused. Storing locks the case, reads its entries again and recomputes the duplicate states inside one transaction; it stores only if a SHA-256 fingerprint of the readable rows, their states and the ticked rows equals the one sent with the previewed form. The pasted text is not kept, only a hash of its cells. | `tests/web_import.rs`, `tests/imports.rs` |
| Other local users on a shared machine reach the port. | Not mitigated yet. Authentication arrives with accounts. Until then, run SteuerWork only on a machine without untrusted local users. | none |

**In a container** the server must listen on all of the container's interfaces, so it accepts `0.0.0.0` or `[::]` there, but only with `STEUERWORK_IN_CONTAINER=true` and never one specific outside address. What keeps it off the network is the host publishing the port on its loopback only; a runtime publishing it on all host interfaces exposes it, and the `Host` check then turns away browsers that use the machine's network name, but not a client that forges the header. Docker's published ports bypass host firewalls, so the deployment files bind to `127.0.0.1` explicitly.

**Not covered yet:** TLS, authentication, sessions, rate limits, uploads other than CSV files read in memory, and any network deployment.
