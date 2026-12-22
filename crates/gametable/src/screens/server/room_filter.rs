//! Which of the lobby's rooms to show: a filter chip (all, waiting, in progress, mine) plus a search
//! over the room and game names.

use crate::net::server_models::ServerRoom;

/// The lobby's room filter chips.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RoomFilter {
    #[default]
    All,
    Waiting,
    InProgress,
    /// Rooms the player owns or has a seat in.
    Mine,
}

impl RoomFilter {
    pub const ALL_FILTERS: [RoomFilter; 4] =
        [RoomFilter::All, RoomFilter::Waiting, RoomFilter::InProgress, RoomFilter::Mine];

    pub fn label(self) -> &'static str {
        match self {
            RoomFilter::All => "All",
            RoomFilter::Waiting => "Waiting",
            RoomFilter::InProgress => "In progress",
            RoomFilter::Mine => "My games",
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            RoomFilter::All => "lb:filter:all",
            RoomFilter::Waiting => "lb:filter:waiting",
            RoomFilter::InProgress => "lb:filter:playing",
            RoomFilter::Mine => "lb:filter:mine",
        }
    }

    fn accepts(self, room: &ServerRoom, my_id: &str) -> bool {
        match self {
            RoomFilter::All => true,
            RoomFilter::Waiting => !room.is_playing(),
            RoomFilter::InProgress => room.is_playing(),
            RoomFilter::Mine => room.owner_id == my_id || room.seats.iter().any(|seat| seat.id == my_id),
        }
    }
}

/// The rooms that pass the chip and contain every word of `search` in their name or game name.
pub fn visible_rooms<'a>(
    rooms: &'a [ServerRoom],
    filter: RoomFilter,
    search: &str,
    my_id: &str,
) -> Vec<&'a ServerRoom> {
    let words: Vec<String> = search.split_whitespace().map(str::to_lowercase).collect();
    rooms
        .iter()
        .filter(|room| filter.accepts(room, my_id))
        .filter(|room| {
            let haystack = format!("{} {}", room.name, room.game_name).to_lowercase();
            words.iter().all(|word| haystack.contains(word))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::server_models::RoomSeat;

    fn room(id: &str, name: &str, game_name: &str, state: &str, owner: &str, seated: &[&str]) -> ServerRoom {
        ServerRoom {
            id: id.into(),
            name: name.into(),
            game_id: "g".into(),
            game_name: game_name.into(),
            owner_id: owner.into(),
            max_players: 4,
            state: state.into(),
            collection_mode: false,
            seats: seated.iter().map(|seat| RoomSeat { id: seat.to_string(), ..RoomSeat::default() }).collect(),
            spectators: 0,
            created_at: 0.0,
        }
    }

    fn rooms() -> Vec<ServerRoom> {
        vec![
            room("1", "Friday Night", "Arkham Horror", "waiting", "ann", &["ann"]),
            room("2", "Casual Lorcana", "Lorcana", "playing", "bob", &["bob", "me"]),
            room("3", "Draft Pod", "Lorcana", "waiting", "me", &[]),
        ]
    }

    fn ids(found: Vec<&ServerRoom>) -> Vec<&str> {
        found.into_iter().map(|room| room.id.as_str()).collect()
    }

    #[test]
    fn chips_split_by_state_and_membership() {
        let rooms = rooms();
        assert_eq!(ids(visible_rooms(&rooms, RoomFilter::All, "", "me")), ["1", "2", "3"]);
        assert_eq!(ids(visible_rooms(&rooms, RoomFilter::Waiting, "", "me")), ["1", "3"]);
        assert_eq!(ids(visible_rooms(&rooms, RoomFilter::InProgress, "", "me")), ["2"]);
        assert_eq!(ids(visible_rooms(&rooms, RoomFilter::Mine, "", "me")), ["2", "3"]);
    }

    #[test]
    fn search_needs_every_word_in_the_room_or_game_name() {
        let rooms = rooms();
        assert_eq!(ids(visible_rooms(&rooms, RoomFilter::All, "lorcana", "me")), ["2", "3"]);
        assert_eq!(ids(visible_rooms(&rooms, RoomFilter::All, "  CASUAL  lor ", "me")), ["2"]);
        assert!(visible_rooms(&rooms, RoomFilter::All, "chess", "me").is_empty());
        // The chip and the search both apply.
        assert_eq!(ids(visible_rooms(&rooms, RoomFilter::Waiting, "lorcana", "me")), ["3"]);
    }
}
