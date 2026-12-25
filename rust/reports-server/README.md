# Match reports

In dk2b settings, save the collector's iroh endpoint ID. In **Saved matches**,
open a recording, move the game clock to the moment you want to discuss, and
choose **Report**. Enter an optional comment and send. The player can turn off **Include
match chat**, which starts checked. An interrupted submission offers a retry
with the same ID. The sender retains the compressed payload locally until the
collector confirms its durable PostgreSQL inbox transaction.

The receiver accepts compressed archives into a durable inbox, sends the
receipt, then processes the archive independently in the background. The
web list displays the sender, report time and comment immediately with a
queued or processing status; it automatically opens the complete analysis
when ready. Interrupted worker jobs are requeued on restart. Failed parsing
preserves the original archive for diagnosis and displays a failed status.
The receiver stores up to 64 snapshots in shared versioned Zstandard blocks, with separate immutable packet IDs and times. Opening a packet decompresses one bounded block; existing JSON and single-packet gzip recordings remain readable. The Iroh wire remains unchanged so older receivers and clients can exchange reports. The optional `dk2b/report-status/1` protocol recovers committed receipts
by authenticated sender, report ID and archive hash. The client checks this
while waiting and before a retry, so a lost response does not require another
full upload. Handshake rejections are logged separately from authenticated
upload failures, and status lookups have capacity even during two concurrent uploads.

One upload carries up to 96 MiB of compressed data and 768 MiB of expanded
JSON. The collector accepts the compressed archive atomically and returns an
error when an admission limit is exceeded (64 retained inbox archives or 1 GiB
compressed in total). Full format validation and the expanded-size limit run
in the background; failures remain visible in the report list.

The collector exposes two interfaces. Friends use iroh to submit reports.
The reviewer opens the HTTP address in a browser. Put the HTTP service behind
your authenticated ingress or access it through port forwarding. Anyone with
HTTP access can read the reports and use the configured analyst model.
Anyone with the iroh endpoint ID can submit a report. The iroh interface has no
method for retrieving another player's data or running a model.

## Run the collector

Create an empty PostgreSQL database and give the service account permission to
create tables there. Set `DATABASE_URL` to its PostgreSQL connection string.
Start `dk2b-reports` with the `reports-web` directory beside the executable.
It prints its public iroh endpoint ID and HTTP address. Linux and Windows use
the same configuration.

| Environment variable | Purpose |
| --- | --- |
| `DATABASE_URL` | PostgreSQL connection string, including the desired TLS policy. |
| `DK2B_REPORT_LISTEN` | HTTP listen address. Defaults to `127.0.0.1:8090`. Set `0.0.0.0:8090` for a pod. |
| `DK2B_REPORT_DATA_DIR` | Writable directory for the receiver identity, icon cache and CLI work files. Defaults to `reports-data` in the working directory. |
| `DK2B_REPORT_KEY_FILE` | Optional file containing the 32 raw bytes of the receiver's iroh secret key. Mount a Kubernetes Secret here or persist the generated `report-identity.key` on a volume. |
| `DK2B_REPORT_WEB_DIR` | Optional override for the built egui browser assets. |
| `DK2B_AI_PROVIDER` | Select `openai`, `codex` or `claude` for the reviewer's chat. |
| `DK2B_AI_BASE_URL`, `DK2B_AI_MODEL`, `DK2B_AI_API_KEY` | OpenAI-compatible base URL, model and optional key. |
| `DK2B_AI_CLI`, `DK2B_AI_MODEL` | Optional CLI executable path and model. Provide the authorized CLI in the pod under the service account. |

Use one active receiver per database. The database stores the submitted
packets, original recommendations, teammate observations, optional player
conversation, and the reviewer's separate chat. Each report's anchor preserves
both the requested clock and the exact source packet ID, including during
pauses. Opening a report displays the original recommendation. Sending a new
analyst question explicitly runs the server's provider at the selected moment.

The browser's **Settings** select the receiver default, an OpenAI-compatible
API, Codex CLI or Claude CLI. Each analyst question carries that selection to
the same provider module used by the desktop agent. Model and API URL are
remembered in this browser; API keys remain in tab memory and are never saved
in browser storage or report history. CLI executables and their login live on
the receiver. Switching CLI providers uses their own default executable, rather
than the other provider's `DK2B_AI_CLI` override.

Reports include the sender's configured party nickname. Older reports fall
back to a shortened sender ID. Select reports using the sidebar checkboxes
and **Delete** to remove their recordings, observations and conversations in
one database operation. A confirmation shows the selected count. Queued and
processing archives cannot be deleted while the worker is importing them;
failed archives can be explicitly deleted.

The web page displays a skeleton before WASM loads and reports download bytes.
The web build emits precompressed gzip files, served through content negotiation.
The timeline, entity matching, inline paragraph layout and localized reference
cards reuse desktop code. Reference datasets load independently of reports and
use the receiver's Dota constants cache; current reference data may differ from
a recorded match's historical patch.

## Build

Build the collector image from the repository root:

```sh
docker buildx build --load --build-context ravenswatch=../mod-ravenswatch-buddy \
  -f rust/reports-server/Dockerfile -t dk2b-reports .
```

Use the same pinned sibling Ravenswatch source revision as the release workflow.
The image includes the browser assets and supports an OpenAI-compatible
provider. For a CLI provider, add its executable to the image and supply its
login using the deployment's secret management. Expose the HTTP port only
through the reviewer's ingress. The iroh endpoint uses its own outbound
discovery and relay connections.

To build without a container, install the `wasm32-unknown-unknown` Rust target
and the `wasm-bindgen-cli` version matching `wasm-bindgen` in `Cargo.lock`.
Run the following from the repository root:

```sh
cargo build --release --locked -p dk2b -p dk2b-reports
python rust/reports-web/build.py --out target/release/reports-web
```


## Buddy report plugins and publication

The report host registers compiled game plugins at startup; Dota 2 and Ravenswatch are enabled by default (`dota2` and `ravenswatch` Cargo features). `GET /api/games`
lists the supported game IDs and archive versions. The existing Iroh upload
and receipt ALPNs, stable identity, database and archive version remain intact;
legacy archives without `game_id` mean Dota 2. New archives explicitly carry
`game_id=dota2` or `game_id=ravenswatch`. Unknown games are rejected before committing a report.

`dota-review` supplies the common egui theme, layout, hero card, timeline,
recommendations, charts, lane geometry, death evidence and heat map. Both
desktop and WASM use it. Dota alone owns its bounded dashboard and scroll policy; other registered games can choose differently. See [plugin UI contract](../../docs/plugin-ui.md). The receiver builds a small versioned derived index
from the received GSI snapshots, and computes it lazily for old reports.
Original metadata and raw packets are unchanged. Terrain is resolved only
against a verified recorded build; the server fetches the pinned reference and
checks its fingerprint at runtime, never bundles terrain in the image.

CI only builds and publishes the Report Server container directly to Docker Hub
as `ultradesu/doka2-buddy`. Set the repository secrets `DOCKERHUB_USERNAME` and
`DOCKERHUB_TOKEN` with write access. Main publishes `latest` and short SHA;
release tags publish that exact tag and short SHA. On Kubernetes, pin an already
published release tag (or digest) instead of relying on `imagePullPolicy: Always`,
which only pulls on pod start. Preserve PostgreSQL, the data volume and Iroh identity.

Run `cargo test --locked -p dota-review -p dk2b-report-types -p dk2b-reports-web -p dk2b-reports`
and `cargo check --locked -p dk2b-reports-web --target wasm32-unknown-unknown`
before release. For end-to-end testing, use the existing
`scripts/report_smoke.py --agent ... --server ... --browser` with an isolated
temporary PostgreSQL instance; never run it against production.

### Ravenswatch recordings

Format 1 uploads contain one to 64 completed original recording archives,
bounded to 80 MiB compressed and 512 MiB validated decoded data in total.
The receiver validates the original rows, rejects untrusted paths and duplicate
filenames, and reconstructs the selected run with the original headless
Ravenswatch indexer in an isolated temporary library. The resulting portable
run uses the existing browser viewer. Dota-specific AI tools are not exposed
for Ravenswatch reports.
