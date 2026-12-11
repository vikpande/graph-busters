# GraphBusters

GraphBusters helps teams investigate missing graph-query paths and review graph changes before release. It explains which graph facts support a result, tests possible relationships as temporary changes, and compares before-and-after snapshots against required path contracts.

Built-in diagnosis uses [Relate](https://github.com/relatedb/relate) in memory and rolls back every trial. Imported graphs and snapshot reviews are also processed in memory; GraphBusters does not modify a graph.

GraphBusters is a working name and has not been cleared for trademark use. The project is independent and is not affiliated with any entertainment franchise.

## Demo video

[Watch GraphBusters diagnosis on Vimeo](https://vimeo.com/1252144551).

[Try the live app](https://graphbusters.onrender.com).

## Visual walkthrough

GraphBusters checks whether the requested path exists. If it does not, it tests candidate relationships one at a time, checks whether each one makes the query match, and discards the trial change. A candidate is a possible explanation, not a confirmed fact.

```mermaid
flowchart TD
    A["Requested path"] --> B{"Path already present?"}
    B -->|Yes| C["Show the path and its supporting edges"]
    B -->|No| D["Try one candidate relationship"]
    D --> E["Check the query with a temporary change"]
    E --> F{"Does the query match?"}
    F -->|Yes| G["List it as a possible explanation"]
    F -->|No| H["Leave it out"]
    G --> I["Discard the trial change"]
    H --> I
    I --> J["Test the next candidate or report the results"]
```

Built-in examples use a Relate transaction and roll it back. Imported graphs use a temporary copy that is discarded after the test.

### Built-in example

The solid lines are relationships already in the graph. The dashed lines are candidate assignments. Both candidates make the query return a result, but neither is saved.

![GraphBusters diagnosing a missing project-to-task path and comparing two possible assignments.](docs/screenshots/graphbusters-diagnosis.png)

### Imported graph example

This CSV example shows the path editor, a missing relationship, two tested candidates, and the source information attached to existing edges.

![GraphBusters importing CSV graph data and showing a path diagnosis with provenance.](docs/screenshots/graphbusters-imported-path.png)

## Example use case: customer-support operations

Imagine a customer-support contact center relying on an online checkout service. Morgan and River are on-call engineers for the service, and incidents need a responder. In the sample change, Morgan's on-call link is removed, River stays on call, and Sky joins the roster. GraphBusters flags Morgan's coverage contract as regressed, Sky's as recovered, and confirms the incident-response path still passes.

The names and graph are synthetic. This illustrates a customer-support operations scenario; it is not a real contact-center dataset.

## How it uses Relate

The built-in scenarios use Relate's in-memory mode. Their synthetic graph is created in `src/lib.rs`; there is no persistent graph file. Each candidate relationship is tested in its own transaction, then rolled back. JSON and CSV imports do not use Relate storage. The web app keeps them in memory for each browser session, expires them after an hour without use, and clears them when the server restarts.

The project draws on [Efficiently Computing Provenance Graphs for Queries with Negation](https://arxiv.org/abs/1701.05699) by Seokki Lee, Sven Koehler, Bertram Ludaescher, and Boris Glavic (2017). The paper uses Datalog rewriting and relational execution. GraphBusters does not implement that algorithm or support general negation.

The project also takes inspiration from [Witness: Why does this query return this row?](https://devpost.com/software/witness-why-does-this-query-return-this-row), which looks at evidence for existing query results. GraphBusters focuses on missing results. It is independent; we do not claim collaboration or shared code.

## Run locally

Install Rust with [rustup](https://rustup.rs/), then open a terminal in the project directory (the folder containing `Cargo.toml`):

```sh
cd /path/to/graphbusters
rustup run stable cargo run
```

The default command runs the CLI example. To launch the local browser UI instead:

```sh
rustup run stable cargo run -- web
```

Open [http://127.0.0.1:3000](http://127.0.0.1:3000) in your browser. The server listens on your computer only. Press `Ctrl-C` to stop it. The CLI and built-in scenarios use an in-memory graph. You do not need a database server or API key. The first build downloads dependencies from crates.io.

The scenario menu has five examples: a missing assignment, an existing assignment, a project with no contributor to test, multiple candidates, and a rule check. In the rule-check example, one candidate already has another task and the other does not. The UI shows the path, supporting edges, test results, and proposed changes. Each proposed change is tested separately, then rolled back.

## Deploy on Render

The repository includes a Render Blueprint and Dockerfile. Push the project to GitHub, then in Render choose **New > Blueprint**, connect the repository, and create the service from `render.yaml`. Render builds the Rust app, starts the browser UI, and provides a public URL. The Blueprint sets the host to `0.0.0.0`; the app reads Render's `PORT` environment variable.

Uploads are stored in memory and separated by a browser-session cookie. They expire after an hour without using the imported graph, and all uploads are cleared when the service restarts or redeploys. The app keeps up to 32 active imported graphs to limit memory use. It has no persistent database. Use synthetic data for a public demo.

## Import a graph

Open **Import and analyze your own graph** in the browser UI to load a JSON graph or a pair of CSV files. The app checks the data and keeps it in memory for your browser session. It does not write uploads to disk or send them to another service. Imported data expires after an hour without use and is cleared when the server stops. Limits are 200 nodes, 1,000 edges, and 5,000 repair candidates per path.

JSON uses `nodes` and `edges`. Nodes require `id` and `label`; `properties` is optional. Edges require `from`, `type`, and `to`; optional `source`, `observed_at`, and `note` fields retain provenance. An optional top-level `query` describes the path to analyze; if present, the importer validates it and fills the path editor automatically:

```json
{
  "nodes": [
    { "id": "project-alpha", "label": "Project", "properties": { "name": "Orchid" } },
    { "id": "contributor-a", "label": "Contributor" },
    { "id": "task-1", "label": "Task" }
  ],
  "edges": [
    {
      "from": "project-alpha",
      "type": "HAS_CONTRIBUTOR",
      "to": "contributor-a",
      "source": "synthetic planning export",
      "observed_at": "2026-01-15",
      "note": "Imported from the contributor roster"
    }
  ],
  "query": {
    "start_id": "project-alpha",
    "end_id": "task-1",
    "node_labels": ["Project", "Contributor", "Task"],
    "edge_types": ["HAS_CONTRIBUTOR", "ASSIGNED_TO"]
  }
}
```

For CSV, provide a nodes file with `id,label` headers and an edges file with `from,type,to,source,observed_at,note` headers. The provenance columns are optional. The nodes file can also include a `properties_json` column containing a JSON object. To fill in the path editor automatically, select a path definition JSON file with the same fields as the top-level JSON `query` object. Otherwise, enter the path in the editor.

In the path editor, enter the start node label and ID, each relationship type and next node label, and the end node ID. Paths can have one to four relationships. GraphBusters checks for that path. If it is missing, it tries adding one relationship at a time and shows which changes make it match. Nothing is saved. The path view shows node labels and IDs, existing relationships, and the proposed relationship as a dashed line. Supporting edges show any provenance supplied in the imported data. The editor does not parse Cypher or filter nodes by their properties.

## Review a graph change

Open **Review a graph change** to compare before-and-after JSON snapshots against required path contracts. Each contract has an ID, a name, and a `query` using the same fields as the path editor. The report shows added, removed, and updated graph records, and identifies contracts that regressed, recovered, passed in both snapshots, or failed in both. A missing endpoint counts as a failed contract.

Snapshots are analyzed in memory and not stored. The browser reviewer does not connect to Neo4j or apply changes. Click **Try sample review** or select the bundled files: [`graph-before.json`](sample-data/graph-before.json), [`graph-after.json`](sample-data/graph-after.json), and [`graph-contracts.json`](sample-data/graph-contracts.json).

For example, one contract can require the checkout service to have Morgan on call:

```json
[
  {
    "id": "morgan-on-call",
    "name": "Morgan remains on call for checkout",
    "query": {
      "start_id": "svc-checkout",
      "end_id": "eng-morgan",
      "node_labels": ["Service", "Engineer"],
      "edge_types": ["HAS_ON_CALL"]
    }
  }
]
```

### Check a pull request

```sh
cargo run -- check sample-data/graph-before.json sample-data/graph-after.json sample-data/graph-contracts.json
```

The sample reports that Morgan lost checkout coverage and tests restoring the removed link in memory. Nothing is written.

The GitHub workflow compares `sample-data/graph-before.json` in the base branch and PR, using the base branch’s contracts. It posts the report in the Actions summary. Regressions do not fail the job; invalid inputs do. To try it on a PR, copy the sample after snapshot over `graph-before.json`.

### Sample upload files

Example files are in [`sample-data/`](sample-data/):

| File(s) | What it demonstrates | How to use |
|---|---|---|
| [`missing-assignment.json`](sample-data/missing-assignment.json) | Missing assignment, with provenance on the existing edge | The path fills in automatically: `Project` / `project-aurora` -> `Contributor` -> `Task` / `task-42` |
| [`longer-path.json`](sample-data/longer-path.json) | Longer path with a missing final relationship | The path fills in automatically: `Organization` / `org-northstar` -> `Team` -> `Contributor` -> `Task` / `task-ops` |
| [`on-call-nodes.csv`](sample-data/on-call-nodes.csv) + [`on-call-edges.csv`](sample-data/on-call-edges.csv) + [`on-call-query.json`](sample-data/on-call-query.json) | CSV import with node properties, provenance, and multiple candidate repairs | Select all three files to fill in the path editor |
| [`graph-before.json`](sample-data/graph-before.json) + [`graph-after.json`](sample-data/graph-after.json) + [`graph-contracts.json`](sample-data/graph-contracts.json) | Snapshot review with a regression, recovery, and a passing path contract | Select the three files in **Review a graph change** |

Run the test suite with:

```sh
rustup run stable cargo test
```

The UI is in [`static/index.html`](static/index.html). The local server and API are in [`src/web.rs`](src/web.rs), the CLI starts in [`src/main.rs`](src/main.rs), snapshot comparison is in [`src/change_review.rs`](src/change_review.rs), and path logic is in [`src/imported_graph.rs`](src/imported_graph.rs). The project uses Relate 1.0.1. See the [Relate Rust API documentation](https://relatedb.ai/docs/reference/api/rust/).

Example CLI output:

```text
GraphBusters: project assignment example
Checking whether project-alpha is linked to task-1 through a contributor
The query returned no rows. Any one of these links would make it return a result:
  contributor-a -[:ASSIGNED_TO]-> task-1
These links are examples, not confirmed assignments.
Query returns a result after rollback: false
```

## How it works

GraphBusters checks whether a requested path exists. If it is missing, it tests possible one-edge changes against the query, reports candidates that make it match, then discards each trial. A candidate is an explanation to investigate, not a confirmed fact.

## Scope

Built-in scenarios use a fixed query with two relationships; imported paths can contain up to four. The app does not parse Cypher, check a domain schema, or test explanations requiring multiple changes. `Unresolved` means no single added edge made the path match. GraphBusters is an experimental prototype, not a general-purpose graph editor or decision tool.

Future work could add branching and property-constrained paths, and user-defined graph rules.

Apache-2.0 licence.
