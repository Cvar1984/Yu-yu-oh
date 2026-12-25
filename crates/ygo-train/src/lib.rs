//! Training the neural bot (M6, `docs/m6-plan.md`): learning from game
//! records (`imitation`: the moves a player made and who won) and by
//! self-play (`selfplay`: the network-guided search's visit shares and
//! who won), both trained with `imitation::train_on`; and learning to
//! build decks from scored ones (`building`).

pub mod building;
pub mod glicko;
pub mod imitation;
pub mod league;
pub mod selfplay;
