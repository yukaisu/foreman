//! `fake-external`：假的對外動作，在流水帳加一行。驗「同一個動作不做兩次」用。
//! 控制程式沒給流水帳（`foreman run` 不帶 `--ledger`）時停下說要給，不算錯、不重試。

use super::{Done, Turn, once};
use crate::engine::outside::Outside;
use foreman_core::decide::Event;

pub fn run(outside: &mut dyn Outside, turn: &Turn) -> Result<Done, String> {
    if let Some(reason) = outside.missing() {
        return Ok(Event::Broken {
            run: turn.run,
            reason,
        }
        .into());
    }
    once(outside, turn)?;
    Ok(turn.passed().into())
}
