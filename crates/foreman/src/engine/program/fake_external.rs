//! `fake-external`：假的對外動作，在流水帳加一行。驗「同一個動作不做兩次」用。

use super::{Turn, once};
use crate::engine::outside::Outside;
use foreman_core::decide::Event;

pub fn run(outside: &mut dyn Outside, turn: &Turn) -> Result<Event, String> {
    once(outside, turn)?;
    Ok(turn.passed())
}
