use core::num::NonZeroUsize;
use std::collections::{BTreeMap, VecDeque};

use serde::{Deserialize, Serialize};

use super::types::{
    Action, Cleanup, ClimberResult, CommitOutcome, CommitVerdict, CommitVote, IdSource, Lens,
    LensAssignment, StepKind,
};
use crate::config::{AgentTarget, Round};
use crate::error::{CommitTreeError, StepLookupError};
use crate::id::{CommitId, StepToken, ThreadId};
use crate::nonempty::NonEmpty;
use crate::scale::Gap;
use crate::tree::CommitNode;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
enum CommitEvalState {
    WaitingForParent,
    Evaluating {
        launched: usize,
        votes: Vec<CommitVote>,
    },
    Decided(CommitOutcome),
}

impl CommitEvalState {
    const fn ready() -> Self {
        Self::Evaluating {
            launched: 0,
            votes: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct TrackedCommit {
    node: CommitNode,
    climber_thread_id: ThreadId,
    state: CommitEvalState,
}

impl TrackedCommit {
    fn record_vote(&mut self, vote: CommitVote, total: usize) -> Option<bool> {
        let CommitEvalState::Evaluating { votes, .. } = &mut self.state else {
            return None;
        };
        votes.push(vote);
        if votes.len() < total {
            return None;
        }
        let passed = votes.iter().filter(|vote| vote.counts_for_change()).count() > total / 2;
        let votes = core::mem::take(votes);
        self.state = CommitEvalState::Decided(if passed {
            CommitOutcome::Passed { votes }
        } else {
            CommitOutcome::Failed { votes }
        });
        Some(passed)
    }

    fn verdict(&self) -> Option<CommitVerdict> {
        let CommitEvalState::Decided(outcome) = &self.state else {
            return None;
        };
        Some(CommitVerdict {
            commit_id: self.node.id.clone(),
            parent_commit: self.node.parent.clone(),
            climber_thread_id: self.climber_thread_id.clone(),
            description: self.node.description.clone(),
            outcome: outcome.clone(),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct ActiveComparison {
    commit_id: CommitId,
    comparer_label: String,
    assignment: LensAssignment,
    thread_id: Option<ThreadId>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ComparingRound {
    climber_labels: Vec<String>,
    primary_climber: AgentTarget,
    commits: BTreeMap<CommitId, TrackedCommit>,
    children_by_parent: BTreeMap<CommitId, Vec<CommitId>>,
    ready_queue: VecDeque<CommitId>,
    active: BTreeMap<StepToken, ActiveComparison>,
    comparers: NonEmpty<AgentTarget>,
    base_commits: Vec<CommitId>,
}

pub(super) enum VoteProgress {
    Pending,
    Complete,
}

pub(super) struct ComparisonResults {
    pub(super) climber_labels: Vec<String>,
    pub(super) primary_climber: AgentTarget,
    pub(super) winning_commits: Vec<CommitId>,
    pub(super) verdicts: Vec<CommitVerdict>,
    pub(super) base_commits: Vec<CommitId>,
}

impl ComparingRound {
    pub(super) fn prepare(
        root: &CommitId,
        finished: &NonEmpty<ClimberResult>,
        base_commits: Vec<CommitId>,
        plan: &Round,
    ) -> Result<Self, CommitTreeError> {
        let mut round = Self {
            climber_labels: plan.climbers.iter().map(AgentTarget::label).collect(),
            primary_climber: plan.climbers.first().clone(),
            base_commits,
            commits: BTreeMap::new(),
            children_by_parent: BTreeMap::new(),
            ready_queue: VecDeque::new(),
            active: BTreeMap::new(),
            comparers: plan.comparers.clone(),
        };
        for result in finished {
            for node in result.tree.nodes() {
                round.add_commit(root, node, result.thread_id.clone())?;
            }
        }
        Ok(round)
    }

    fn add_commit(
        &mut self,
        root: &CommitId,
        node: &CommitNode,
        climber_thread_id: ThreadId,
    ) -> Result<(), CommitTreeError> {
        if self.commits.contains_key(&node.id) {
            return Err(CommitTreeError::DuplicateCommit {
                commit: node.id.clone(),
            });
        }
        let state = if &node.parent == root {
            self.ready_queue.push_back(node.id.clone());
            CommitEvalState::ready()
        } else {
            CommitEvalState::WaitingForParent
        };
        self.children_by_parent
            .entry(node.parent.clone())
            .or_default()
            .push(node.id.clone());
        self.commits.insert(
            node.id.clone(),
            TrackedCommit {
                node: node.clone(),
                climber_thread_id,
                state,
            },
        );
        Ok(())
    }

    pub(super) fn active_count(&self) -> usize {
        self.active.len()
    }

    pub(super) fn active_thread_ids(&self) -> impl Iterator<Item = &ThreadId> {
        self.active
            .values()
            .filter_map(|entry| entry.thread_id.as_ref())
    }

    pub(super) fn lookup_step(&self, token: &StepToken) -> Result<StepKind, StepLookupError> {
        self.active
            .get(token)
            .map(|entry| StepKind::Comparer {
                commit: entry.commit_id.clone(),
            })
            .ok_or_else(|| StepLookupError::unknown(token))
    }

    pub(super) fn record_launched(
        &mut self,
        token: &StepToken,
        thread_id: ThreadId,
    ) -> Result<String, StepLookupError> {
        let entry = self
            .active
            .get_mut(token)
            .ok_or_else(|| StepLookupError::unknown(token))?;
        entry.thread_id = Some(thread_id);
        Ok(entry.comparer_label.clone())
    }

    pub(super) fn cancel(&mut self) -> Vec<Cleanup> {
        let mut cleanup = Vec::new();
        for (token, active) in core::mem::take(&mut self.active) {
            if let Some(thread_id) = active.thread_id {
                cleanup.push(Cleanup::InterruptAndArchiveThread { thread_id });
            }
            cleanup.push(Cleanup::ComparisonDir { token });
        }
        cleanup.extend(Cleanup::abandon(
            self.commits
                .keys()
                .cloned()
                .chain(core::mem::take(&mut self.base_commits))
                .collect(),
        ));
        cleanup
    }

    pub(super) fn record_vote(
        &mut self,
        token: &StepToken,
        winner: Lens,
        gap: Gap,
        actions: &mut Vec<Action>,
    ) -> Result<VoteProgress, StepLookupError> {
        let active = self
            .active
            .remove(token)
            .ok_or_else(|| StepLookupError::unknown(token))?;
        let thread_id = active
            .thread_id
            .ok_or_else(|| StepLookupError::unknown(token))?;
        actions.push(Action::ArchiveThread {
            thread_id: thread_id.clone(),
        });
        actions.push(Action::Cleanup(Cleanup::ComparisonDir {
            token: token.clone(),
        }));

        let commit_id = active.commit_id;
        let child_won = active.assignment.child_won(winner);
        let vote = CommitVote {
            comparer: active.comparer_label,
            thread_id,
            child_won,
            gap,
        };
        if let Some(passed) = self
            .commits
            .get_mut(&commit_id)
            .and_then(|tracked| tracked.record_vote(vote, self.comparers.len().get()))
        {
            if passed {
                promote_children(self, &commit_id);
            } else {
                prune_descendants(self, &commit_id);
            }
        }

        if self.is_complete() {
            Ok(VoteProgress::Complete)
        } else {
            Ok(VoteProgress::Pending)
        }
    }

    pub(super) fn fill_slots(
        &mut self,
        max_concurrency: NonZeroUsize,
        ids: &mut dyn IdSource,
    ) -> Vec<Action> {
        let mut actions = Vec::new();

        while self.active.len() < max_concurrency.get() {
            let Some(commit_id) = self.ready_queue.pop_front() else {
                break;
            };
            let Some(tracked) = self.commits.get_mut(&commit_id) else {
                continue;
            };
            let CommitEvalState::Evaluating { launched, .. } = &mut tracked.state else {
                continue;
            };
            let target = self.comparers.get_wrapping(*launched).clone();
            *launched += 1;
            let token = ids.next_step_token();
            let assignment = LensAssignment {
                a_is_child: ids.flip_a_is_child(),
            };
            let parent_commit = tracked.node.parent.clone();
            let child_commit = tracked.node.id.clone();
            let has_unlaunched_comparers = *launched < self.comparers.len().get();

            let comparer_label = target.label();
            self.active.insert(
                token.clone(),
                ActiveComparison {
                    commit_id: commit_id.clone(),
                    comparer_label,
                    assignment,
                    thread_id: None,
                },
            );
            actions.push(Action::LaunchComparer {
                token,
                target,
                parent_commit,
                child_commit,
                assignment,
            });

            if has_unlaunched_comparers {
                self.ready_queue.push_front(commit_id);
            }
        }

        actions
    }

    pub(super) fn results(&self, root: &CommitId) -> ComparisonResults {
        let verdicts = self
            .commits
            .values()
            .filter_map(TrackedCommit::verdict)
            .collect();

        ComparisonResults {
            climber_labels: self.climber_labels.clone(),
            primary_climber: self.primary_climber.clone(),
            winning_commits: topological_winners(self, root),
            verdicts,
            base_commits: self.base_commits.clone(),
        }
    }

    fn is_complete(&self) -> bool {
        self.active.is_empty()
            && self
                .commits
                .values()
                .all(|tracked| matches!(tracked.state, CommitEvalState::Decided(_)))
    }
}

fn promote_children(round: &mut ComparingRound, parent: &CommitId) {
    let children = round
        .children_by_parent
        .get(parent)
        .cloned()
        .unwrap_or_default();
    let mut promoted = Vec::with_capacity(children.len());
    for child_id in children {
        if let Some(child) = round.commits.get_mut(&child_id)
            && let CommitEvalState::WaitingForParent = &mut child.state
        {
            child.state = CommitEvalState::ready();
            promoted.push(child_id);
        }
    }
    push_front_in_order(&mut round.ready_queue, promoted);
}

fn push_front_in_order(queue: &mut VecDeque<CommitId>, items: Vec<CommitId>) {
    for item in items.into_iter().rev() {
        queue.push_front(item);
    }
}

fn prune_descendants(round: &mut ComparingRound, failed_commit: &CommitId) {
    let mut stack = round
        .children_by_parent
        .get(failed_commit)
        .cloned()
        .unwrap_or_default();
    while let Some(descendant_id) = stack.pop() {
        if let Some(descendant) = round.commits.get_mut(&descendant_id) {
            descendant.state = CommitEvalState::Decided(CommitOutcome::Pruned);
        }
        if let Some(grand_children) = round.children_by_parent.get(&descendant_id) {
            stack.extend(grand_children.iter().cloned());
        }
    }
}

fn topological_winners(round: &ComparingRound, root: &CommitId) -> Vec<CommitId> {
    let mut ordered = Vec::new();
    let mut queue = VecDeque::new();
    if let Some(root_children) = round.children_by_parent.get(root) {
        for child in root_children {
            queue.push_back(child.clone());
        }
    }
    while let Some(id) = queue.pop_front() {
        if let Some(tracked) = round.commits.get(&id)
            && let CommitEvalState::Decided(CommitOutcome::Passed { .. }) = &tracked.state
        {
            ordered.push(id.clone());
            if let Some(children) = round.children_by_parent.get(&id) {
                for child in children {
                    queue.push_back(child.clone());
                }
            }
        }
    }
    ordered
}
