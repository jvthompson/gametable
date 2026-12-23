//! The Set / tag-group filter buttons, Sort menu and search box shared by every filterable card
//! list (the deck editor's pool and the table's card library), so they all filter the same way
//! (see `gametable_core::card_filters`). Port of `src/ui/kit/card_filter_bar.lua`.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use gametable_core::card_filters::{
    CardFilterSelection, CardSortOrder, card_matches_filters, sort_card_definitions_with_fields,
};
use gametable_core::models::{CardDefinition, CardList, FieldDefinition, GameDefinition, GameSet, TagGroup};

use crate::app::Frame;
use crate::graphics::draw_list::Color;
use crate::ui::filter_menu::{FilterOption, trigger_width};
use crate::ui::text_field::TextFieldOptions;
use crate::ui::widgets::{ButtonOptions, ButtonVariant, IconButtonOptions};

/// The filter bar's choices for one card list.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CardFilterState {
    /// Tag group id -> tags a card must have one of.
    pub selected: HashMap<String, HashSet<String>>,
    /// Tag group id -> tags that hide a card.
    pub excluded: HashMap<String, HashSet<String>>,
    pub sets: HashSet<String>,
    pub query: String,
    /// `"set"`, `"name"`, a tag group id, or `None` for the game's order.
    pub sort_key: Option<String>,
    /// The last answer of [`visible_indices`](Self::visible_indices). Never takes part in equality.
    cache: VisibleCache,
    /// The last answer of [`cards_per_set`](Self::cards_per_set). Never takes part in equality.
    set_counts: SetCountsCache,
}

/// How many cards each set holds, kept for as long as the cards stay the same.
#[derive(Debug, Default)]
struct SetCountsCache(Mutex<Option<(CardList, CardsPerSet)>>);

type CardsPerSet = Arc<HashMap<String, usize>>;

impl Clone for SetCountsCache {
    fn clone(&self) -> Self {
        SetCountsCache::default()
    }
}

impl PartialEq for SetCountsCache {
    fn eq(&self, _other: &Self) -> bool {
        true
    }
}

/// What a list showed last time and what it was worked out from, so a list that is drawn every frame is
/// only filtered again when the game or the choices change.
#[derive(Debug, Default)]
struct VisibleCache(Mutex<Option<CachedVisible>>);

#[derive(Debug)]
struct CachedVisible {
    cards: CardList,
    tag_groups: Vec<TagGroup>,
    sets: Vec<GameSet>,
    field_schema: Vec<FieldDefinition>,
    choices: ChoiceKey,
    indices: Arc<Vec<usize>>,
}

/// The filter choices an answer was worked out for.
#[derive(Debug, Clone, PartialEq)]
struct ChoiceKey {
    selected: HashMap<String, HashSet<String>>,
    excluded: HashMap<String, HashSet<String>>,
    sets: HashSet<String>,
    query: String,
    sort_key: Option<String>,
}

impl Clone for VisibleCache {
    fn clone(&self) -> Self {
        VisibleCache::default()
    }
}

impl PartialEq for VisibleCache {
    fn eq(&self, _other: &Self) -> bool {
        true
    }
}

impl CardFilterState {
    /// `newState(game)`: nothing selected, nothing excluded, no search.
    pub fn new(game: &GameDefinition) -> CardFilterState {
        let mut state = CardFilterState::default();
        state.clear(game);
        state
    }

    /// Resets every Set/Type filter; leaves the sort key and search alone.
    pub fn clear(&mut self, game: &GameDefinition) {
        self.sets.clear();
        self.selected = game.tag_groups.iter().map(|group| (group.id.clone(), HashSet::new())).collect();
        self.excluded = self.selected.clone();
    }

    /// True when any Set/Type filter is on (search and sort don't count).
    pub fn is_filtered(&self) -> bool {
        !self.sets.is_empty()
            || self.selected.values().any(|tags| !tags.is_empty())
            || self.excluded.values().any(|tags| !tags.is_empty())
    }

    /// The number of cards in each set, by set id (cards in no set are not counted). Counted in one pass
    /// and kept until the cards change.
    pub fn cards_per_set(&self, game: &GameDefinition) -> Arc<HashMap<String, usize>> {
        let mut cache = self.set_counts.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((cards, counts)) = cache.as_ref()
            && cards == game.cards()
        {
            return counts.clone();
        }
        let mut counts: HashMap<String, usize> = HashMap::new();
        for set_id in game.cards().iter().filter_map(|card| card.set_id.as_deref()) {
            *counts.entry(set_id.to_string()).or_default() += 1;
        }
        let counts = Arc::new(counts);
        *cache = Some((game.cards().clone(), counts.clone()));
        counts
    }

    fn choices(&self) -> ChoiceKey {
        ChoiceKey {
            selected: self.selected.clone(),
            excluded: self.excluded.clone(),
            sets: self.sets.clone(),
            query: self.query.clone(),
            sort_key: self.sort_key.clone(),
        }
    }

    /// The game's cards that pass the filters, in the chosen order.
    pub fn visible<'game>(&self, game: &'game GameDefinition) -> Vec<&'game CardDefinition> {
        self.visible_indices(game).iter().map(|&index| &game.cards()[index]).collect()
    }

    /// Where the cards that pass the filters are in the game's card list, in the chosen order. The answer
    /// is kept until the cards, the game's tags, sets or fields, or the choices change, so asking for it on
    /// every frame costs only the comparison.
    pub fn visible_indices(&self, game: &GameDefinition) -> Arc<Vec<usize>> {
        let choices = self.choices();
        let mut cache = self.cache.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(cached) = cache.as_ref()
            && cached.choices == choices
            && &cached.cards == game.cards()
            && cached.tag_groups == game.tag_groups
            && cached.sets == game.sets
            && cached.field_schema == game.field_schema
        {
            return cached.indices.clone();
        }
        let cards: Vec<&CardDefinition> = self.filter_and_sort(game);
        let index_of_card: HashMap<*const CardDefinition, usize> =
            game.cards().iter().enumerate().map(|(index, card)| (card as *const CardDefinition, index)).collect();
        let indices: Arc<Vec<usize>> = Arc::new(
            cards.into_iter().filter_map(|card| index_of_card.get(&(card as *const CardDefinition)).copied()).collect(),
        );
        *cache = Some(CachedVisible {
            cards: game.cards().clone(),
            tag_groups: game.tag_groups.clone(),
            sets: game.sets.clone(),
            field_schema: game.field_schema.clone(),
            choices,
            indices: indices.clone(),
        });
        indices
    }

    fn filter_and_sort<'game>(&self, game: &'game GameDefinition) -> Vec<&'game CardDefinition> {
        let selection = CardFilterSelection {
            included_tags_by_group_id: self.selected.clone(),
            excluded_tags_by_group_id: self.excluded.clone(),
            selected_set_ids: self.sets.clone(),
            search_query: self.query.clone(),
        };
        let matching: Vec<&CardDefinition> =
            game.cards().iter().filter(|card| card_matches_filters(card, &game.tag_groups, &selection)).collect();
        match &self.sort_key {
            None => matching,
            Some(key) => sort_card_definitions_with_fields(
                &matching,
                &CardSortOrder::from_key(key),
                &game.sets,
                &game.tag_groups,
                &game.field_schema,
            ),
        }
    }
}

/// A button placed before the filters in compact mode (`opts.leading`).
#[derive(Debug, Clone, Copy)]
pub struct LeadingButton<'a> {
    pub label: &'a str,
    pub icon: Option<&'a str>,
    pub id: &'a str,
    pub variant: ButtonVariant,
}

/// Every distinct extra field name across the game's cards (first-seen casing kept, compared
/// ignoring case), alphabetical.
pub fn extra_field_names(game: &GameDefinition) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut names = Vec::new();
    for card in game.cards() {
        for key in card.extra_fields.keys() {
            if seen.insert(key.to_ascii_lowercase()) {
                names.push(key.clone());
            }
        }
    }
    names.sort_by_key(|name| name.to_ascii_lowercase());
    names
}

impl Frame<'_> {
    /// `drawFilters`: "Clear Filters" plus a wrapped row of filter buttons and the Sort menu
    /// from `y`. Draws nothing for a game with no sets, tag groups or leading buttons. With
    /// `compact`, everything shares one wrapped row and Clear Filters comes last, only while a
    /// filter is on. Returns the y below it and the leading button clicked, if any.
    #[allow(clippy::too_many_arguments)]
    pub fn card_filters(
        &mut self,
        prefix: &str,
        state: &mut CardFilterState,
        game: &GameDefinition,
        x: f32,
        y: f32,
        width: f32,
        compact: bool,
        leading: &[LeadingButton],
    ) -> (f32, Option<usize>) {
        let groups: Vec<_> = game.tag_groups.iter().filter(|group| !group.tags.is_empty()).collect();
        if game.sets.is_empty() && groups.is_empty() && leading.is_empty() {
            return (y, None);
        }
        let mut row_y = y + 12.0;
        let clear_id = format!("{prefix}:clear");
        let clear_options = ButtonOptions::text().icon("filter_alt_off").id(&clear_id);
        if !compact {
            if self.button("Clear Filters", x - 8.0, row_y, None, Some(40.0), &clear_options) {
                state.clear(game);
            }
            row_y += 44.0;
        }
        let mut flow_x = x;
        let mut place = |width_needed: f32, row_y: &mut f32| {
            if flow_x + width_needed > x + width && flow_x > x {
                flow_x = x;
                *row_y += 48.0;
            }
            let placed = flow_x;
            flow_x += width_needed + 8.0;
            placed
        };
        let mut leading_clicked = None;
        for (index, button) in leading.iter().enumerate() {
            let options = ButtonOptions {
                variant: button.variant,
                icon: button.icon,
                id: Some(button.id),
                ..ButtonOptions::default()
            };
            let button_width = self.button_width(button.label, &options);
            let button_x = place(button_width, &mut row_y);
            if self.button(button.label, button_x, row_y, Some(button_width), Some(40.0), &options) {
                leading_clicked = Some(index);
            }
        }
        if !leading.is_empty() && (!game.sets.is_empty() || !groups.is_empty()) {
            let separator_x = place(1.0, &mut row_y);
            let color = self.palette().outline_variant;
            self.fill_rect(separator_x, row_y + 8.0, 1.0, 24.0, 0.0, color);
        }
        if game.sets.is_empty() && groups.is_empty() {
            return (row_y + 40.0, leading_clicked);
        }
        if !game.sets.is_empty() {
            let counts = state.cards_per_set(game);
            let options: Vec<FilterOption> = game
                .sets
                .iter()
                .map(|set| {
                    let count = counts.get(set.id.as_str()).copied().unwrap_or(0);
                    FilterOption::new(set.id.clone(), format!("{} ({count})", set.name))
                })
                .collect();
            let label_width = trigger_width(self, &format!("Set ({})", state.sets.len()));
            let set_x = place(label_width, &mut row_y);
            self.multi_select(&format!("{prefix}:sets"), set_x, row_y, "Set", &options, &mut state.sets, None);
        }
        for group in &groups {
            let options: Vec<FilterOption> =
                group.tags.iter().map(|tag| FilterOption::new(tag.clone(), tag.clone())).collect();
            let selected_count = state.selected.get(&group.id).map_or(0, HashSet::len);
            let group_x = place(trigger_width(self, &format!("{} ({selected_count})", group.name)), &mut row_y);
            let mut selected = state.selected.remove(&group.id).unwrap_or_default();
            let mut excluded = state.excluded.remove(&group.id).unwrap_or_default();
            let menu_id = format!("{prefix}:g:{}", group.id);
            self.multi_select(&menu_id, group_x, row_y, &group.name, &options, &mut selected, Some(&mut excluded));
            state.selected.insert(group.id.clone(), selected);
            state.excluded.insert(group.id.clone(), excluded);
        }
        let mut sort_options = Vec::new();
        if !game.sets.is_empty() {
            sort_options.push(FilterOption::new(CardSortOrder::BY_SET_KEY, "Set"));
        }
        sort_options.push(FilterOption::new(CardSortOrder::BY_NAME_KEY, "Name (A-Z)"));
        sort_options.extend(groups.iter().map(|group| FilterOption::new(group.id.clone(), group.name.clone())));
        sort_options.extend(
            game.field_schema
                .iter()
                .filter(|field| field.sortable)
                .map(|field| FilterOption::new(CardSortOrder::field_key(&field.key), field.label.clone())),
        );
        let sort_label = sort_options
            .iter()
            .find(|option| Some(&option.id) == state.sort_key.as_ref())
            .map_or_else(|| "Sort".to_string(), |option| format!("Sort: {}", option.name));
        let sort_x = place(trigger_width(self, &sort_label), &mut row_y);
        (state.sort_key, _) =
            self.sort_menu(&format!("{prefix}:sort"), sort_x, row_y, &sort_options, state.sort_key.take());
        if compact && state.is_filtered() {
            let button_width = self.button_width("Clear Filters", &clear_options);
            let clear_x = place(button_width, &mut row_y);
            if self.button("Clear Filters", clear_x, row_y, Some(button_width), Some(40.0), &clear_options) {
                state.clear(game);
            }
        }
        (row_y + 40.0, leading_clicked)
    }

    /// `drawSearch`: a 44-tall search field (name or id, or `:field text`) with a clear button;
    /// typing `:` offers the game's extra field names. Returns the y below it.
    #[allow(clippy::too_many_arguments)]
    pub fn card_search(
        &mut self,
        prefix: &str,
        state: &mut CardFilterState,
        game: &GameDefinition,
        x: f32,
        y: f32,
        width: f32,
        label_background: Option<Color>,
        clear_color: Option<Color>,
    ) -> f32 {
        let id = format!("{prefix}:search");
        let field_width = width - if state.query.is_empty() { 0.0 } else { 44.0 };
        let options = TextFieldOptions {
            hint: Some("Search by name or ID, or :field text (numbers: :cost >=3, :cost 2..4)"),
            height: Some(44.0),
            label_background,
            ..TextFieldOptions::label("Search")
        };
        self.text_field(&id, x, y, field_width, &mut state.query, &options);
        if !state.query.is_empty() {
            let clear_id = format!("{prefix}:clearq");
            let clear_options =
                IconButtonOptions { color: clear_color, ..IconButtonOptions::tooltip("Clear search").id(&clear_id) };
            if self.icon_button("clear", x + width - 40.0, y + 2.0, &clear_options) {
                state.query.clear();
            }
        }
        self.field_suggestions(&id, state, game, x, y + 44.0, width);
        y + 44.0
    }

    /// The `:fieldName` autocomplete popup under the search field while it has focus and the
    /// query is still a bare `:name` token. Up/Down move the highlight (wrapping); Enter or a
    /// click fills in `:name ` to keep typing.
    #[allow(clippy::too_many_arguments)]
    fn field_suggestions(
        &mut self,
        id: &str,
        state: &mut CardFilterState,
        game: &GameDefinition,
        x: f32,
        y: f32,
        width: f32,
    ) {
        if self.ui.focus.as_deref() != Some(id) {
            return;
        }
        let Some(typed) = state.query.strip_prefix(':').filter(|rest| !rest.contains(' ')) else { return };
        let typed = typed.to_ascii_lowercase();
        let names: Vec<String> = extra_field_names(game)
            .into_iter()
            .filter(|name| typed.is_empty() || name.to_ascii_lowercase().contains(&typed))
            .collect();
        if names.is_empty() {
            return;
        }
        if let Some(index) = self.suggestion_popup(id, &typed, &names, x, y, width) {
            state.query = format!(":{} ", names[index]);
            self.ui.focus_field_at_end(id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gametable_core::models::TagGroup;

    fn game() -> GameDefinition {
        let mut game = GameDefinition::new("g", "Game");
        game.tag_groups.push(TagGroup { id: "type".into(), name: "Type".into(), tags: vec!["Hero".into()] });
        let mut card = CardDefinition::new("c1", "Alpha");
        card.extra_fields.insert("Cost", 1.0);
        card.extra_fields.insert("cost", 2.0);
        card.extra_fields.insert("Attack", 3.0);
        card.types.push("Hero".into());
        game.cards_mut().push(card);
        game.cards_mut().push(CardDefinition::new("c2", "Beta"));
        game
    }

    #[test]
    fn extra_field_names_are_deduplicated_ignoring_case() {
        assert_eq!(extra_field_names(&game()), vec!["Attack".to_string(), "Cost".to_string()]);
    }

    #[test]
    fn filtering_and_clearing() {
        let game = game();
        let mut state = CardFilterState::new(&game);
        assert!(!state.is_filtered());
        assert_eq!(state.visible(&game).len(), 2);
        state.selected.get_mut("type").unwrap().insert("Hero".into());
        assert!(state.is_filtered());
        assert_eq!(state.visible(&game).iter().map(|card| card.id.as_str()).collect::<Vec<_>>(), ["c1"]);
        state.query = "zzz".into();
        state.clear(&game);
        assert!(!state.is_filtered());
        assert_eq!(state.query, "zzz", "clear leaves the search alone");
    }

    #[test]
    fn cards_are_counted_per_set_in_one_pass_and_recounted_when_they_change() {
        let mut game = game();
        let state = CardFilterState::new(&game);
        assert!(state.cards_per_set(&game).is_empty(), "the sample cards are in no set");
        for (index, set) in ["a", "a", "b"].into_iter().enumerate() {
            let mut card = CardDefinition::new(format!("s{index}"), "S");
            card.set_id = Some(set.into());
            game.cards_mut().push(card);
        }
        let counts = state.cards_per_set(&game);
        assert_eq!((counts.get("a"), counts.get("b"), counts.get("c")), (Some(&2), Some(&1), None));
        assert!(Arc::ptr_eq(&counts, &state.cards_per_set(&game)), "kept while the cards stay as they are");
        game.cards_mut().get_mut(3).unwrap().set_id = Some("b".into());
        assert_eq!(state.cards_per_set(&game).get("b"), Some(&2));
    }

    #[test]
    fn the_filtered_list_is_kept_until_the_cards_or_the_choices_change() {
        let mut game = game();
        let mut state = CardFilterState::new(&game);
        state.sort_key = Some("name".into());
        let first = state.visible_indices(&game);
        assert_eq!(*first, [0, 1]);
        assert!(Arc::ptr_eq(&first, &state.visible_indices(&game)), "asked again, it is not worked out again");
        assert!(!Arc::ptr_eq(&first, &state.clone().visible_indices(&game)), "a copy of the choices starts afresh");

        // A card edited in place (as the editor does) is noticed.
        game.cards_mut().get_mut(0).unwrap().card_title = "Zulu".into();
        let after_edit = state.visible_indices(&game);
        assert_eq!(*after_edit, [1, 0], "sorted by name, Zulu is now last");
        assert_eq!(
            state.visible(&game).iter().map(|card| card.card_title.as_str()).collect::<Vec<_>>(),
            ["Beta", "Zulu"]
        );

        // So are a new card, a changed choice, and a changed tag list.
        game.cards_mut().push(CardDefinition::new("c3", "Alpha"));
        assert_eq!(*state.visible_indices(&game), [2, 1, 0]);
        state.query = "alp".into();
        assert_eq!(*state.visible_indices(&game), [2]);
        state.query.clear();
        state.selected.get_mut("type").unwrap().insert("Hero".into());
        assert_eq!(*state.visible_indices(&game), [0]);
        game.tag_groups[0].tags.clear();
        assert_eq!(state.visible_indices(&game).len(), 1, "the group still lists the cards that have the tag");
    }
}
