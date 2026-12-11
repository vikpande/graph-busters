use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet};

const MAX_PATH_NODES: usize = 5;
const MAX_REPAIRS: usize = 5_000;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct GraphNode {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub properties: Map<String, Value>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct GraphEdge {
    pub from: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub to: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub observed_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct ImportedGraph {
    pub nodes: Vec<GraphNode>,
    pub edges: Vec<GraphEdge>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub query: Option<PathQuery>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct PathQuery {
    pub start_id: String,
    pub end_id: String,
    pub node_labels: Vec<String>,
    pub edge_types: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PathStatus {
    Present,
    Missing,
    Unresolved,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct RepairCandidate {
    pub edge: GraphEdge,
    pub supporting_facts: Vec<GraphEdge>,
    pub query_satisfied: bool,
    pub edit_cost: usize,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct PathDiagnosis {
    pub status: PathStatus,
    pub baseline_answer_present: bool,
    pub answer_present_after_rollback: bool,
    pub supporting_facts: Vec<GraphEdge>,
    pub repairs: Vec<RepairCandidate>,
    pub explanation: String,
}

impl ImportedGraph {
    pub fn validate(&self) -> Result<(), String> {
        if self.nodes.is_empty() {
            return Err("Add at least one node to the graph.".into());
        }
        if self.nodes.len() > 200 {
            return Err("Graphs can contain up to 200 nodes.".into());
        }
        if self.edges.len() > 1_000 {
            return Err("Graphs can contain up to 1,000 edges.".into());
        }

        let mut nodes = HashMap::new();
        for node in &self.nodes {
            if node.id.trim().is_empty() || node.label.trim().is_empty() {
                return Err("Each node needs an ID and label.".into());
            }
            if nodes.insert(node.id.as_str(), node).is_some() {
                return Err(format!("Node IDs must be unique. Duplicate: {}", node.id));
            }
        }

        for edge in &self.edges {
            if edge.kind.trim().is_empty() {
                return Err("Each edge needs a relationship type.".into());
            }
            if !nodes.contains_key(edge.from.as_str()) {
                return Err(format!(
                    "This edge starts at {}, but that ID is not in the node list.",
                    edge.from
                ));
            }
            if !nodes.contains_key(edge.to.as_str()) {
                return Err(format!(
                    "This edge ends at {}, but that ID is not in the node list.",
                    edge.to
                ));
            }
        }
        if let Some(query) = &self.query {
            validate_query(self, query)?;
        }
        Ok(())
    }
}

pub fn diagnose(graph: &ImportedGraph, query: &PathQuery) -> Result<PathDiagnosis, String> {
    graph.validate()?;
    validate_query(graph, query)?;

    if let Some(path) = find_path(graph, query, None) {
        return Ok(PathDiagnosis {
            status: PathStatus::Present,
            baseline_answer_present: true,
            answer_present_after_rollback: true,
            supporting_facts: path,
            repairs: Vec::new(),
            explanation: "This path already exists in the graph.".into(),
        });
    }

    let mut repairs = Vec::new();
    let mut seen = HashSet::new();
    for gap in 0..query.edge_types.len() {
        let prefixes = reachable_prefixes(graph, query, gap);
        let suffixes = reachable_suffixes(graph, query, gap);
        for from in prefixes.keys() {
            for to in suffixes.keys() {
                let edge_type = &query.edge_types[gap];
                let key = (from.clone(), edge_type.clone(), to.clone());
                if !seen.insert(key.clone())
                    || graph
                        .edges
                        .iter()
                        .any(|edge| edge.from == key.0 && edge.kind == key.1 && edge.to == key.2)
                {
                    continue;
                }

                let edge = GraphEdge {
                    from: from.clone(),
                    kind: edge_type.clone(),
                    to: to.clone(),
                    source: None,
                    observed_at: None,
                    note: Some("Proposed change. Not saved.".into()),
                };
                let mut trial_graph = graph.clone();
                trial_graph.edges.push(edge.clone());
                let Some(path) = find_path(&trial_graph, query, None) else {
                    continue;
                };
                if repairs.len() == MAX_REPAIRS {
                    return Err(format!(
                        "More than {MAX_REPAIRS} repairs matched. Narrow the graph or path and try again."
                    ));
                }

                let supporting_facts = path
                    .into_iter()
                    .filter(|fact| {
                        fact.from != edge.from || fact.kind != edge.kind || fact.to != edge.to
                    })
                    .collect();
                repairs.push(RepairCandidate {
                    edge,
                    supporting_facts,
                    query_satisfied: true,
                    edit_cost: 1,
                });
            }
        }
    }
    repairs.sort_by(|left, right| {
        right
            .query_satisfied
            .cmp(&left.query_satisfied)
            .then_with(|| left.edit_cost.cmp(&right.edit_cost))
            .then_with(|| left.edge.from.cmp(&right.edge.from))
            .then_with(|| left.edge.kind.cmp(&right.edge.kind))
            .then_with(|| left.edge.to.cmp(&right.edge.to))
    });

    if repairs.is_empty() {
        Ok(PathDiagnosis {
            status: PathStatus::Unresolved,
            baseline_answer_present: false,
            answer_present_after_rollback: false,
            supporting_facts: Vec::new(),
            repairs,
            explanation: "Adding one relationship did not make the path match.".into(),
        })
    } else {
        Ok(PathDiagnosis {
            status: PathStatus::Missing,
            baseline_answer_present: false,
            answer_present_after_rollback: false,
            supporting_facts: Vec::new(),
            explanation: format!(
                "The path matched in {} separate test{}. Nothing was saved.",
                repairs.len(),
                if repairs.len() == 1 { "" } else { "s" }
            ),
            repairs,
        })
    }
}

pub fn path_exists(graph: &ImportedGraph, query: &PathQuery) -> Result<bool, String> {
    let mut snapshot = graph.clone();
    snapshot.query = None;
    if snapshot.nodes.is_empty() && snapshot.edges.is_empty() {
        validate_query_shape(query)?;
        return Ok(false);
    }
    snapshot.validate()?;
    validate_query_shape(query)?;

    let start_label = &query.node_labels[0];
    let end_label = query
        .node_labels
        .last()
        .expect("path has at least two nodes");
    let start_matches = graph
        .nodes
        .iter()
        .any(|node| node.id == query.start_id && node.label == *start_label);
    let end_matches = graph
        .nodes
        .iter()
        .any(|node| node.id == query.end_id && node.label == *end_label);
    if !start_matches || !end_matches {
        return Ok(false);
    }

    Ok(find_path(graph, query, None).is_some())
}

pub(crate) fn path_with_edge(graph: &ImportedGraph, query: &PathQuery, edge: &GraphEdge) -> bool {
    if !graph.nodes.iter().any(|node| node.id == edge.from)
        || !graph.nodes.iter().any(|node| node.id == edge.to)
        || !graph
            .nodes
            .iter()
            .any(|node| node.id == query.start_id && node.label == query.node_labels[0])
    {
        return false;
    }
    find_path(graph, query, Some(edge)).is_some()
}

fn validate_query(graph: &ImportedGraph, query: &PathQuery) -> Result<(), String> {
    validate_query_shape(query)?;

    let nodes_by_id: HashMap<&str, &GraphNode> = graph
        .nodes
        .iter()
        .map(|node| (node.id.as_str(), node))
        .collect();
    let Some(start) = nodes_by_id.get(query.start_id.as_str()) else {
        return Err(format!(
            "Start node ID wasn't found in the imported graph: {}",
            query.start_id
        ));
    };
    if start.label != query.node_labels[0] {
        return Err(format!(
            "{} is labeled {}, not {}.",
            start.id, start.label, query.node_labels[0]
        ));
    }
    let Some(end) = nodes_by_id.get(query.end_id.as_str()) else {
        return Err(format!(
            "End node ID wasn't found in the imported graph: {}",
            query.end_id
        ));
    };
    if end.label
        != *query
            .node_labels
            .last()
            .expect("path has at least two nodes")
    {
        return Err(format!(
            "{} is labeled {}, not {}.",
            end.id,
            end.label,
            query
                .node_labels
                .last()
                .expect("path has at least two nodes")
        ));
    }
    Ok(())
}

fn validate_query_shape(query: &PathQuery) -> Result<(), String> {
    if query.node_labels.len() < 2 || query.node_labels.len() > MAX_PATH_NODES {
        return Err(format!("A path needs 2 to {MAX_PATH_NODES} node labels."));
    }
    if query.edge_types.len() + 1 != query.node_labels.len() {
        return Err("Add one relationship type between each pair of node labels.".into());
    }
    if query.start_id.trim().is_empty() || query.end_id.trim().is_empty() {
        return Err("Choose a start node ID and an end node ID.".into());
    }
    if query
        .node_labels
        .iter()
        .any(|label| label.trim().is_empty())
        || query
            .edge_types
            .iter()
            .any(|edge_type| edge_type.trim().is_empty())
    {
        return Err("Fill in every node label and relationship type.".into());
    }
    Ok(())
}

fn find_path(
    graph: &ImportedGraph,
    query: &PathQuery,
    hypothetical: Option<&GraphEdge>,
) -> Option<Vec<GraphEdge>> {
    fn walk(
        graph: &ImportedGraph,
        query: &PathQuery,
        hypothetical: Option<&GraphEdge>,
        current: &str,
        edge_index: usize,
    ) -> Option<Vec<GraphEdge>> {
        if edge_index == query.edge_types.len() {
            return (current == query.end_id).then(Vec::new);
        }
        let expected_type = &query.edge_types[edge_index];
        let expected_label = &query.node_labels[edge_index + 1];
        for edge in graph
            .edges
            .iter()
            .chain(hypothetical.into_iter())
            .filter(|edge| edge.from == current && edge.kind == *expected_type)
        {
            let target = graph.nodes.iter().find(|node| node.id == edge.to)?;
            if target.label != *expected_label {
                continue;
            }
            if let Some(mut tail) = walk(graph, query, hypothetical, &edge.to, edge_index + 1) {
                let mut path = vec![edge.clone()];
                path.append(&mut tail);
                return Some(path);
            }
        }
        None
    }

    walk(graph, query, hypothetical, &query.start_id, 0)
}

fn reachable_prefixes(
    graph: &ImportedGraph,
    query: &PathQuery,
    gap: usize,
) -> HashMap<String, Vec<GraphEdge>> {
    let mut reachable = HashMap::from([(query.start_id.clone(), Vec::new())]);
    for edge_index in 0..gap {
        let mut next = HashMap::new();
        for (current, prefix) in &reachable {
            for edge in graph
                .edges
                .iter()
                .filter(|edge| edge.from == *current && edge.kind == query.edge_types[edge_index])
            {
                if graph.nodes.iter().any(|node| {
                    node.id == edge.to && node.label == query.node_labels[edge_index + 1]
                }) {
                    let mut path = prefix.clone();
                    path.push(edge.clone());
                    next.entry(edge.to.clone()).or_insert(path);
                }
            }
        }
        reachable = next;
    }
    reachable
}

fn reachable_suffixes(
    graph: &ImportedGraph,
    query: &PathQuery,
    gap: usize,
) -> HashMap<String, Vec<GraphEdge>> {
    let mut reachable = HashMap::from([(query.end_id.clone(), Vec::new())]);
    for edge_index in (gap + 1..query.edge_types.len()).rev() {
        let mut previous = HashMap::new();
        for (current, suffix) in &reachable {
            for edge in graph
                .edges
                .iter()
                .filter(|edge| edge.to == *current && edge.kind == query.edge_types[edge_index])
            {
                if graph
                    .nodes
                    .iter()
                    .any(|node| node.id == edge.from && node.label == query.node_labels[edge_index])
                {
                    let mut path = vec![edge.clone()];
                    path.extend(suffix.clone());
                    previous.entry(edge.from.clone()).or_insert(path);
                }
            }
        }
        reachable = previous;
    }
    reachable
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_graph() -> ImportedGraph {
        ImportedGraph {
            nodes: vec![
                GraphNode {
                    id: "p".into(),
                    label: "Project".into(),
                    properties: Map::new(),
                },
                GraphNode {
                    id: "c1".into(),
                    label: "Contributor".into(),
                    properties: Map::new(),
                },
                GraphNode {
                    id: "c2".into(),
                    label: "Contributor".into(),
                    properties: Map::new(),
                },
                GraphNode {
                    id: "t".into(),
                    label: "Task".into(),
                    properties: Map::new(),
                },
            ],
            edges: vec![
                GraphEdge {
                    from: "p".into(),
                    kind: "HAS_CONTRIBUTOR".into(),
                    to: "c1".into(),
                    source: Some("synthetic import".into()),
                    observed_at: Some("2026-01-01".into()),
                    note: None,
                },
                GraphEdge {
                    from: "p".into(),
                    kind: "HAS_CONTRIBUTOR".into(),
                    to: "c2".into(),
                    source: None,
                    observed_at: None,
                    note: None,
                },
            ],
            query: None,
        }
    }

    fn sample_query() -> PathQuery {
        PathQuery {
            start_id: "p".into(),
            end_id: "t".into(),
            node_labels: vec!["Project".into(), "Contributor".into(), "Task".into()],
            edge_types: vec!["HAS_CONTRIBUTOR".into(), "ASSIGNED_TO".into()],
        }
    }

    #[test]
    fn finds_one_edge_repairs_and_preserves_edge_provenance() {
        let graph = sample_graph();
        let diagnosis = diagnose(&graph, &sample_query()).unwrap();

        assert_eq!(diagnosis.status, PathStatus::Missing);
        assert_eq!(diagnosis.repairs.len(), 2);
        assert_eq!(
            diagnosis.repairs[0].supporting_facts[0].source.as_deref(),
            Some("synthetic import")
        );
        assert_eq!(graph.edges.len(), 2);
        assert!(!diagnosis.answer_present_after_rollback);
    }

    #[test]
    fn recognizes_a_present_path() {
        let mut graph = sample_graph();
        graph.edges.push(GraphEdge {
            from: "c1".into(),
            kind: "ASSIGNED_TO".into(),
            to: "t".into(),
            source: None,
            observed_at: None,
            note: None,
        });

        let diagnosis = diagnose(&graph, &sample_query()).unwrap();
        assert_eq!(diagnosis.status, PathStatus::Present);
        assert!(diagnosis.baseline_answer_present);
        assert_eq!(diagnosis.supporting_facts.len(), 2);
    }

    #[test]
    fn rejects_dangling_relationships_and_inconsistent_paths() {
        let mut graph = sample_graph();
        graph.edges.push(GraphEdge {
            from: "p".into(),
            kind: "BROKEN".into(),
            to: "unknown".into(),
            source: None,
            observed_at: None,
            note: None,
        });
        assert!(graph.validate().unwrap_err().contains("ends at"));

        let graph = sample_graph();
        let mut query = sample_query();
        query.edge_types.pop();
        assert!(diagnose(&graph, &query)
            .unwrap_err()
            .contains("relationship type"));
    }

    #[test]
    fn validates_optional_suggested_query_in_json_graphs() {
        let graph: ImportedGraph = serde_json::from_str(
            r#"{
                "nodes":[
                    {"id":"p","label":"Project"},
                    {"id":"t","label":"Task"}
                ],
                "edges":[],
                "query":{
                    "start_id":"p",
                    "end_id":"t",
                    "node_labels":["Project","Task"],
                    "edge_types":["OWNS"]
                }
            }"#,
        )
        .unwrap();
        assert!(graph.validate().is_ok());

        let mut invalid = graph;
        invalid.query.as_mut().unwrap().start_id = "missing".into();
        assert!(invalid.validate().unwrap_err().contains("Start node ID"));
    }
}
