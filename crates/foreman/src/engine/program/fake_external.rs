//! `fake-external`：假的對外動作，在流水帳加一行。驗「同一個動作不做兩次」用。

use super::{Done, Turn, once};
use crate::engine::outside::Outside;

pub fn run(outside: &mut dyn Outside, turn: &Turn) -> Result<Done, String> {
    once(outside, turn)?;
    Ok(turn.passed().into())
}
