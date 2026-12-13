use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet, VecDeque};

use crate::error::CommitTreeError;
use crate::id::CommitId;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommitNode {
    pub id: CommitId,
    pub parent: CommitId,
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "RawCommitTree", into = "RawCommitTree")]
pub struct CommitTree {
    root: CommitId,
    nodes: Vec<CommitNode>,
}

#[derive(Serialize, Deserialize)]
struct RawCommitTree {
    root: CommitId,
    nodes: Vec<CommitNode>,
}

impl TryFrom<RawCommitTree> for CommitTree {
    type Error = CommitTreeError;

    fn try_from(raw: RawCommitTree) -> Result<Self, Self::Error> {
        Self::new(raw.root, raw.nodes)
    }
}

impl From<CommitTree> for RawCommitTree {
    fn from(tree: CommitTree) -> Self {
        Self {
            root: tree.root,
            nodes: tree.nodes,
        }
    }
}

impl CommitTree {
    pub fn new(root: CommitId, nodes: Vec<CommitNode>) -> Result<Self, CommitTreeError> {
        let mut by_id = BTreeMap::new();
        for node in &nodes {
            if node.id == root {
                return Err(CommitTreeError::RootInCommitTree { root });
            }
            if by_id.insert(node.id.clone(), node.parent.clone()).is_some() {
                return Err(CommitTreeError::DuplicateCommit {
                    commit: node.id.clone(),
                });
            }
        }

        for (commit, parent) in &by_id {
            if parent != &root && !by_id.contains_key(parent) {
                return Err(CommitTreeError::UnknownCommitParent {
                    commit: commit.clone(),
                    parent: parent.clone(),
                });
            }
        }

        if let Some(cyclic) = first_unreachable_from_root(&root, &by_id) {
            return Err(CommitTreeError::CommitCycle {
                commit: cyclic.clone(),
            });
        }

        Ok(Self { root, nodes })
    }

    #[must_use]
    pub const fn root(&self) -> &CommitId {
        &self.root
    }

    #[must_use]
    pub fn nodes(&self) -> &[CommitNode] {
        &self.nodes
    }

    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }
}

fn first_unreachable_from_root<'tree>(
    root: &CommitId,
    parent_by_commit: &'tree BTreeMap<CommitId, CommitId>,
) -> Option<&'tree CommitId> {
    let mut children_map: BTreeMap<&CommitId, Vec<&CommitId>> = BTreeMap::new();
    for (commit, parent) in parent_by_commit {
        children_map.entry(parent).or_default().push(commit);
    }
    let mut visited = HashSet::with_capacity(parent_by_commit.len());
    let mut queue = VecDeque::new();
    if let Some(root_children) = children_map.get(root) {
        for child in root_children {
            visited.insert(*child);
            queue.push_back(*child);
        }
    }
    while let Some(current) = queue.pop_front() {
        if let Some(children) = children_map.get(current) {
            for child in children {
                if visited.insert(*child) {
                    queue.push_back(*child);
                }
            }
        }
    }
    parent_by_commit.keys().find(|id| !visited.contains(*id))
}
