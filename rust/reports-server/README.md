# Match reports

In dk2b settings, save the collector's iroh endpoint ID. In **Saved matches**,
open a recording, move the game clock to the moment you want to discuss, and
choose **Report**. Enter a comment and send. The player can turn off **Include
match chat**, which starts checked. An interrupted submission offers a retry
with the same ID. The sender retains the compressed payload locally until the
collector confirms its PostgreSQL transaction.

The receiver streams compressed snapshots into PostgreSQL using binary COPY.
Opening a packet decompresses only that packet; existing JSON recordings stay
readable. The optional `dk2b/report-status/1` protocol recovers committed receipts
by authenticated sender, report ID and archive hash. The client checks this
while waiting and before a retry, so a lost response does not require another
full upload. Handshake rejections are logged separately from authenticated
upload failures, and status lookups have capacity even during two full imports.

One upload carries up to 96 MiB of compressed data and 768 MiB of expanded
JSON. The collector accepts the whole report atomically and returns an error
when a limit is exceeded.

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
one database operation. A confirmation shows the selected count.

The web page displays a skeleton before WASM loads and reports download bytes.
The web build emits precompressed gzip files, served through content negotiation.
The timeline, entity matching, inline paragraph layout and localized reference
cards reuse desktop code. Reference datasets load independently of reports and
use the receiver's Dota constants cache; current reference data may differ from
a recorded match's historical patch.

## Build

Build the collector image from the repository root:

```sh
docker build -f rust/reports-server/Dockerfile -t dk2b-reports .
```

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
