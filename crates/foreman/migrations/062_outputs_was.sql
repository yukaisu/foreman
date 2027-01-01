-- 資料檔第 62 版：產出資料夾搬過家的，記下搬之前在哪（`foreman outputs move`，cmd_outputs_move.rs）。
-- was：搬之前的完整路徑，那裡留著指到新位置的捷徑；沒搬過、或搬回原處（`foreman outputs back`）之後是空的。
-- 搬的時候 dir 改成新位置、was 記舊位置；搬回時 dir 改回 was、was 清空（store/writer.rs 的 move_outputs）。
-- 這一版之前記的每一列都沒搬過，was 是空的。
-- 只加一欄、不動既有的列。舊版程式碰到這一版會拒開（schema.rs 的 refuse_newer）。
-- 合併之後這個檔不能再改。

ALTER TABLE outputs ADD COLUMN was TEXT CHECK (was IS NULL OR was LIKE '/%');
