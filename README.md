# GraphBusters

GraphBusters is a Rust prototype for investigating empty results from graph queries. It checks the requested path and tests whether adding a relationship would make it match. Built-in checks use [Relate](https://github.com/relatedb/relate), and each proposed change is rolled back.

GraphBusters is a working name and has not been cleared for trademark use. The project is independent and is not affiliated with any entertainment franchise.

## Demo video

[Watch GraphBusters diagnosis on Vimeo](https://vimeo.com/1252144551).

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

## Example use case

The demo graph has a project, a contributor, and a task. The query checks whether the contributor is assigned to the task. In the missing-assignment scenario, that relationship is absent, so the app tests it as a temporary change. All demo data is synthetic.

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

Open **Review a graph change** to compare before-and-after JSON snapshots against required path contracts. A contract contains an ID, a name, and a `query` with the same fields as the path editor. The report lists added, removed, and updated nodes and relationships, and shows which contracts regressed, recovered, passed in both snapshots, or failed in both. A missing endpoint counts as a failed contract for that snapshot.

The snapshots are analyzed in memory for the request and are not stored. This prototype does not connect to Neo4j or GitHub and does not apply changes. The **Try sample review** button demonstrates the flow; its source files are [`graph-before.json`](sample-data/graph-before.json), [`graph-after.json`](sample-data/graph-after.json), and [`graph-contracts.json`](sample-data/graph-contracts.json).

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

1. Create a synthetic graph with a project, contributor, and task.
2. Check whether the expected path exists.
3. Find contributors connected to the project and task.
4. Try each possible assignment in a separate transaction.
5. Run the query again, then roll back the transaction.
6. Show the assignments that made the query return a result.

The library functions take a Relate connection plus project and task IDs. IDs must be unique strings, and there must be no active transaction. Use an isolated test graph; this API is not designed for live databases.

## Scope

The built-in scenarios use one fixed query with two relationships. Imported graphs support typed paths with up to four relationships. The app tests one added relationship at a time. It does not parse Cypher or check a domain schema. It may miss explanations that need more than one change. A proposed edge shows how the query responds, but it does not prove that the relationship is true. `Unresolved` means no single added relationship made the path match.

## Algorithm and research direction

For built-in scenarios, each proposed edge is tested in a separate Relate transaction, then rolled back. Imported-graph checks use an in-memory copy and discard each proposed change. Future work could add branching paths, property filters, and user-defined rules. This is not a general-purpose graph solver.

## Next steps

- Support branching and property-constrained imported query paths.
- Let users define allowed edits and graph rules.
- Compare candidate explanations by edit cost.
- Run path contracts as a GitHub Actions check against Neo4j snapshots.
- Add reproducible benchmark cases and a brute-force baseline.

## Project status

This experimental v0.1.0 release includes five synthetic scenarios, an in-memory importer for small JSON and CSV graphs, and a snapshot reviewer for fixed-path contracts. The one-task-per-contributor rule is an example, not a general constraint engine. GraphBusters is not a general-purpose editor or decision tool. Browser automation tests have not been added.

Apache-2.0 licence.
