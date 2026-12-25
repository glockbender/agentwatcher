//! What Git is asked about a branch before the remote is asked for its default one, what the
//! answers mean, and the commands that add the repository's own rule for the branch or take it
//! away. The shell runs them, each in the repository's folder.

use crate::git_rules::{
    DeletionPreview, INVALID_BRANCH, PROJECT_RULE_NOT_SAVED, PROTECTED_BRANCH_KEY,
    UNREADABLE_REPOSITORY, can_name_a_branch, protected_spellings,
};

/// Why the page has no answer, or a change was not made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Problem {
    InvalidBranch,
    UnreadableRepository,
    NotSaved,
}

impl Problem {
    pub const fn text(self) -> &'static str {
        match self {
            Self::InvalidBranch => INVALID_BRANCH,
            Self::UnreadableRepository => UNREADABLE_REPOSITORY,
            Self::NotSaved => PROJECT_RULE_NOT_SAVED,
        }
    }
}

/// How Git ended, and what it wrote; bytes that are no text may be replaced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    pub status: i32,
    pub output: String,
}

/// Git's arguments for the four questions about `branch`, in the order `Reading::of` takes their
/// answers: whether the folder is a repository, whether the name can be a branch's, and the
/// values of `PROTECTED_BRANCH_KEY` in the repository's own configuration and with the files it
/// includes.
///
/// # Errors
///
/// `InvalidBranch` for a name not worth asking Git about.
pub fn questions(branch: &str) -> Result<[Vec<String>; 4], Problem> {
    if !can_name_a_branch(branch) {
        return Err(Problem::InvalidBranch);
    }
    Ok([
        owned(&["rev-parse", "--show-toplevel"]),
        owned(&["check-ref-format", &format!("refs/heads/{branch}")]),
        values_question("--no-includes"),
        values_question("--includes"),
    ])
}

/// What a repository says about a branch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reading {
    pub preview: DeletionPreview,
    /// The values of `PROTECTED_BRANCH_KEY` in the repository's own configuration.
    own: Vec<String>,
}

impl Reading {
    /// Reads the answers to `questions(branch)`.
    ///
    /// # Errors
    ///
    /// `InvalidBranch` for a name Git would not take, `UnreadableRepository` for a folder that is
    /// no repository or a configuration Git cannot read.
    pub fn of(branch: &str, answers: &[Answer; 4]) -> Result<Self, Problem> {
        let [root, name, own, included] = answers;
        if root.status != 0 {
            return Err(Problem::UnreadableRepository);
        }
        match name.status {
            0 => {}
            1 => return Err(Problem::InvalidBranch),
            _ => return Err(Problem::UnreadableRepository),
        }
        let own = values(own)?;
        let preview = DeletionPreview::of(branch, &own, &values(included)?);
        Ok(Self { preview, own })
    }

    /// What Git runs, in order, so that the repository's own rule for `branch` stands
    /// (`protected`) or is gone; nothing where that is so already, or where no rule of its own
    /// decides. Git locks the configuration for each write and only the branch's own values are
    /// named, so other branches stay, also ones a second working copy writes meanwhile. Every
    /// spelling goes, since each of them protects the branch.
    pub fn changes(&self, branch: &str, protected: bool) -> Vec<Change> {
        match (protected, self.preview) {
            (true, DeletionPreview::DependsOnRemote) => vec![Change {
                arguments: change_arguments("--replace-all", &[branch, branch]),
                accepted: &[0],
            }],
            (false, DeletionPreview::ProjectRule) => protected_spellings(branch, &self.own)
                .iter()
                .map(|spelling| Change {
                    arguments: change_arguments("--unset-all", &[spelling]),
                    // 5: the value is not there. Another writer may have taken it away already.
                    accepted: &[0, 5],
                })
                .collect(),
            _ => Vec::new(),
        }
    }
}

/// One command of a change. A status outside `accepted` is `Problem::NotSaved`, and the rest is
/// not run. What came of it all is read again afterwards.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub arguments: Vec<String>,
    pub accepted: &'static [i32],
}

fn values_question(includes: &str) -> Vec<String> {
    owned(&[
        "config",
        "--local",
        includes,
        "--null",
        "--get-all",
        PROTECTED_BRANCH_KEY,
    ])
}

/// The values, each ended by a zero byte. Status 1 is a key with none.
fn values(answer: &Answer) -> Result<Vec<String>, Problem> {
    if !matches!(answer.status, 0 | 1) {
        return Err(Problem::UnreadableRepository);
    }
    Ok(answer
        .output
        .split('\0')
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .collect())
}

fn change_arguments(action: &str, values: &[&str]) -> Vec<String> {
    let mut arguments = owned(&[
        "config",
        "--local",
        "--fixed-value",
        action,
        "--",
        PROTECTED_BRANCH_KEY,
    ]);
    arguments.extend(owned(values));
    arguments
}

fn owned(words: &[&str]) -> Vec<String> {
    words.iter().map(|&word| word.to_owned()).collect()
}
