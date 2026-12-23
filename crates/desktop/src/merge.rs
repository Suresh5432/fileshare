//! Saving a note that may have changed since the user began to type in it.

/// An edit: delete `delete` characters at `position`, then insert `insert` there.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Edit {
    pub position: usize,
    pub delete: usize,
    pub insert: String,
}

/// The one edit that turns `from` into `to`.
fn difference(from: &[char], to: &[char]) -> Edit {
    let same = |(a, b): &(&char, &char)| a == b;
    let start = from.iter().zip(to).take_while(same).count();
    let (rest, new) = (&from[start..], &to[start..]);
    let end = rest.iter().rev().zip(new.iter().rev());
    let end = end.take_while(same).count();
    Edit {
        position: start,
        delete: rest.len() - end,
        insert: new[..new.len() - end].iter().collect(),
    }
}

/// What the user did to `base` to get `mine`, as an edit of `now`: `base` as it is
/// after someone else's edits. `None` if the user changed nothing. Where both changed
/// the same place, both texts are kept, theirs first.
pub(crate) fn rebase(base: &str, mine: &str, now: &str) -> Option<Edit> {
    let [base, mine, now] = [base, mine, now].map(|text| text.chars().collect::<Vec<_>>());
    let edit = difference(&base, &mine);
    if edit.delete == 0 && edit.insert.is_empty() {
        return None;
    }
    let theirs = difference(&base, &now);
    let inserted = theirs.insert.chars().count();
    let nothing = theirs.delete == 0 && inserted == 0;
    if nothing || edit.position + edit.delete <= theirs.position {
        Some(edit)
    } else if edit.position >= theirs.position + theirs.delete {
        Some(Edit {
            position: edit.position - theirs.delete + inserted,
            ..edit
        })
    } else {
        Some(Edit {
            position: theirs.position + inserted,
            delete: 0,
            insert: edit.insert,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn merged(base: &str, mine: &str, now: &str) -> String {
        let mut text: Vec<char> = now.chars().collect();
        if let Some(edit) = rebase(base, mine, now) {
            let end = edit.position + edit.delete;
            text.splice(edit.position..end, edit.insert.chars());
        }
        text.into_iter().collect()
    }

    #[test]
    fn both_edits_are_kept() {
        assert_eq!(merged("one two", "one two!", "one two"), "one two!");
        assert_eq!(merged("one two", "one two", "zero one"), "zero one");
        assert_eq!(
            merged("milk\neggs", "milk 2l\neggs", "milk\neggs\ntea"),
            "milk 2l\neggs\ntea"
        );
        assert_eq!(
            merged("milk\neggs", "milk\neggs\ntea", "é milk\neggs"),
            "é milk\neggs\ntea"
        );
        assert_eq!(merged("milk\neggs", "milk", "2 milk\neggs"), "2 milk");
        assert_eq!(
            merged("a cat", "a dog", "a cow"),
            "a cowdog",
            "the same place"
        );
        assert_eq!(merged("", "mine", "theirs"), "minetheirs");
        assert_eq!(merged("aaa", "", "aaaa"), "a");
    }
}
