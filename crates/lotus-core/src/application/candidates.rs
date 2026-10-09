use std::collections::BTreeSet;

/// Distinct applications matching one piece of identity evidence.
/// The common, unambiguous case does not allocate a collection.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ApplicationCandidates<T> {
    candidates: Candidates<T>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum Candidates<T> {
    Unique(T),
    Ambiguous(BTreeSet<T>),
}

impl<T: Clone + Ord> ApplicationCandidates<T> {
    #[must_use]
    pub const fn new(candidate: T) -> Self {
        Self {
            candidates: Candidates::Unique(candidate),
        }
    }

    pub fn insert(&mut self, candidate: T) {
        match &mut self.candidates {
            Candidates::Unique(existing) if *existing != candidate => {
                self.candidates =
                    Candidates::Ambiguous(BTreeSet::from([existing.clone(), candidate]));
            }
            Candidates::Ambiguous(candidates) => {
                candidates.insert(candidate);
            }
            Candidates::Unique(_) => {}
        }
    }

    #[must_use]
    pub const fn unique(&self) -> Option<&T> {
        match &self.candidates {
            Candidates::Unique(candidate) => Some(candidate),
            Candidates::Ambiguous(_) => None,
        }
    }

    #[must_use]
    pub fn count(&self) -> usize {
        match &self.candidates {
            Candidates::Unique(_) => 1,
            Candidates::Ambiguous(candidates) => candidates.len(),
        }
    }
}
