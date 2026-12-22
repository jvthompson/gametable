//! A game's cards, stored so that copies of the game share them.
//!
//! The game definition editor copies the whole game for every undo step and in many other places.
//! With one `Arc` per card, a copy is a list of pointers, and an edit gives only the cards it touches
//! their own copy (`Arc::make_mut`). Comparing two copies skips every card they still share.
//!
//! It reads like a `Vec<CardDefinition>`: indexing, `iter`, `push`, `retain` and so on work on whole
//! cards, so most code that handled the plain list is unchanged.

use std::ops::{Index, IndexMut};
use std::sync::Arc;

use super::CardDefinition;

#[derive(Debug, Clone, Default)]
pub struct CardList {
    cards: Vec<Arc<CardDefinition>>,
}

impl CardList {
    pub fn new() -> CardList {
        CardList::default()
    }

    pub fn len(&self) -> usize {
        self.cards.len()
    }

    pub fn is_empty(&self) -> bool {
        self.cards.is_empty()
    }

    pub fn get(&self, index: usize) -> Option<&CardDefinition> {
        self.cards.get(index).map(|card| &**card)
    }

    pub fn first(&self) -> Option<&CardDefinition> {
        self.cards.first().map(|card| &**card)
    }

    pub fn last(&self) -> Option<&CardDefinition> {
        self.cards.last().map(|card| &**card)
    }

    pub fn iter(&self) -> impl DoubleEndedIterator<Item = &CardDefinition> + ExactSizeIterator {
        self.cards.iter().map(|card| &**card)
    }

    /// The shared cards themselves, for code that wants to keep or compare the pointers.
    pub fn shared(&self) -> &[Arc<CardDefinition>] {
        &self.cards
    }

    /// Whether every card of `other` is the very same shared card as the one here (a cheap "nothing
    /// was edited" check; false does not mean the cards differ, only that they are not shared).
    pub fn shares_every_card_with(&self, other: &CardList) -> bool {
        self.cards.len() == other.cards.len()
            && self.cards.iter().zip(&other.cards).all(|(first, second)| Arc::ptr_eq(first, second))
    }

    /// A card to edit. If another copy of the game still shares it, this one gets its own first.
    pub fn get_mut(&mut self, index: usize) -> Option<&mut CardDefinition> {
        self.cards.get_mut(index).map(Arc::make_mut)
    }

    /// Every card, to edit. Prefer [`get_mut`](Self::get_mut) when only some cards change: this gives
    /// each card visited its own copy if it is shared.
    pub fn iter_mut(&mut self) -> impl DoubleEndedIterator<Item = &mut CardDefinition> + ExactSizeIterator {
        self.cards.iter_mut().map(Arc::make_mut)
    }

    /// Edits only the cards for which `wants_edit` is true. Cards that need no change stay shared with
    /// other copies of the game (an undo snapshot, say), which `iter_mut` would not guarantee.
    pub fn edit_where(
        &mut self,
        wants_edit: impl Fn(&CardDefinition) -> bool,
        mut edit: impl FnMut(&mut CardDefinition),
    ) {
        for card in &mut self.cards {
            if wants_edit(card) {
                edit(Arc::make_mut(card));
            }
        }
    }

    pub fn push(&mut self, card: CardDefinition) {
        self.cards.push(Arc::new(card));
    }

    pub fn insert(&mut self, index: usize, card: CardDefinition) {
        self.cards.insert(index, Arc::new(card));
    }

    /// Takes a card out of the list (cloned only if another copy of the game still shares it).
    pub fn remove(&mut self, index: usize) -> CardDefinition {
        Arc::unwrap_or_clone(self.cards.remove(index))
    }

    pub fn truncate(&mut self, length: usize) {
        self.cards.truncate(length);
    }

    pub fn clear(&mut self) {
        self.cards.clear();
    }

    pub fn swap(&mut self, first: usize, second: usize) {
        self.cards.swap(first, second);
    }

    /// Keeps the cards for which `keep` is true.
    pub fn retain(&mut self, mut keep: impl FnMut(&CardDefinition) -> bool) {
        self.cards.retain(|card| keep(card));
    }

    /// Sorts by a key; equal keys keep their order.
    pub fn sort_by_key<K: Ord>(&mut self, mut key: impl FnMut(&CardDefinition) -> K) {
        self.cards.sort_by_key(|card| key(card));
    }

    /// Plain copies of every card.
    pub fn to_vec(&self) -> Vec<CardDefinition> {
        self.iter().cloned().collect()
    }
}

impl Index<usize> for CardList {
    type Output = CardDefinition;

    fn index(&self, index: usize) -> &CardDefinition {
        &self.cards[index]
    }
}

impl IndexMut<usize> for CardList {
    fn index_mut(&mut self, index: usize) -> &mut CardDefinition {
        Arc::make_mut(&mut self.cards[index])
    }
}

impl PartialEq for CardList {
    /// Equal when the cards are equal; cards shared between the two lists are not even looked at.
    fn eq(&self, other: &CardList) -> bool {
        self.cards.len() == other.cards.len()
            && self
                .cards
                .iter()
                .zip(&other.cards)
                .all(|(first, second)| Arc::ptr_eq(first, second) || **first == **second)
    }
}

impl From<Vec<CardDefinition>> for CardList {
    fn from(cards: Vec<CardDefinition>) -> CardList {
        cards.into_iter().collect()
    }
}

impl FromIterator<CardDefinition> for CardList {
    fn from_iter<I: IntoIterator<Item = CardDefinition>>(cards: I) -> CardList {
        // Pushed into a fresh list: collecting straight from a `Vec<CardDefinition>` would reuse its (much
        // larger) allocation for the pointers and keep it.
        let cards = cards.into_iter();
        let mut shared = Vec::with_capacity(cards.size_hint().0);
        for card in cards {
            shared.push(Arc::new(card));
        }
        CardList { cards: shared }
    }
}

impl Extend<CardDefinition> for CardList {
    fn extend<I: IntoIterator<Item = CardDefinition>>(&mut self, cards: I) {
        self.cards.extend(cards.into_iter().map(Arc::new));
    }
}

impl<'a> IntoIterator for &'a mut CardList {
    type Item = &'a mut CardDefinition;
    type IntoIter = std::iter::Map<
        std::slice::IterMut<'a, Arc<CardDefinition>>,
        fn(&'a mut Arc<CardDefinition>) -> &'a mut CardDefinition,
    >;

    fn into_iter(self) -> Self::IntoIter {
        self.cards.iter_mut().map(Arc::make_mut as fn(&'a mut Arc<CardDefinition>) -> &'a mut CardDefinition)
    }
}

impl<'a> IntoIterator for &'a CardList {
    type Item = &'a CardDefinition;
    type IntoIter =
        std::iter::Map<std::slice::Iter<'a, Arc<CardDefinition>>, fn(&'a Arc<CardDefinition>) -> &'a CardDefinition>;

    fn into_iter(self) -> Self::IntoIter {
        fn as_card(card: &Arc<CardDefinition>) -> &CardDefinition {
            card
        }
        self.cards.iter().map(as_card as fn(&'a Arc<CardDefinition>) -> &'a CardDefinition)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(titles: &[&str]) -> CardList {
        titles.iter().enumerate().map(|(index, title)| CardDefinition::new(format!("c{index}"), *title)).collect()
    }

    #[test]
    fn a_copy_shares_the_cards_and_an_edit_unshares_only_the_edited_one() {
        let original = list(&["A", "B", "C"]);
        let mut copy = original.clone();
        assert!(copy.shares_every_card_with(&original));

        copy[1].card_title = "Bee".to_string();
        assert_eq!(original[1].card_title, "B", "the original is untouched");
        assert_eq!(copy[1].card_title, "Bee");
        assert!(Arc::ptr_eq(&original.shared()[0], &copy.shared()[0]), "unedited cards are still shared");
        assert!(!Arc::ptr_eq(&original.shared()[1], &copy.shared()[1]));
        assert!(!copy.shares_every_card_with(&original));
    }

    #[test]
    fn equality_looks_at_card_contents_and_skips_shared_cards() {
        let first = list(&["A", "B"]);
        let mut second = first.clone();
        assert_eq!(first, second);
        second[0].card_title = "Changed".to_string();
        assert_ne!(first, second);
        second[0].card_title = "A".to_string();
        assert_eq!(first, second, "equal contents in separate allocations are equal");
        assert!(!first.shares_every_card_with(&second));
    }

    #[test]
    fn it_works_like_a_list_of_cards() {
        let mut cards = list(&["A", "B", "C", "D"]);
        cards.push(CardDefinition::new("e", "E"));
        cards.insert(0, CardDefinition::new("z", "Z"));
        assert_eq!(cards.len(), 6);
        assert_eq!(cards.first().map(|card| card.id.as_str()), Some("z"));
        assert_eq!(cards.last().map(|card| card.id.as_str()), Some("e"));
        let removed = cards.remove(0);
        assert_eq!(removed.id, "z");
        cards.retain(|card| card.card_title != "B");
        let titles: Vec<&str> = cards.iter().map(|card| card.card_title.as_str()).collect();
        assert_eq!(titles, ["A", "C", "D", "E"]);
        cards.sort_by_key(|card| std::cmp::Reverse(card.card_title.clone()));
        assert_eq!(cards[0].card_title, "E");
        for card in cards.iter_mut() {
            card.card_title.push('!');
        }
        assert!(cards.iter().all(|card| card.card_title.ends_with('!')));
        let copies = cards.to_vec();
        assert_eq!(copies.len(), 4);
        cards.truncate(1);
        assert_eq!(cards.len(), 1);
    }
}
