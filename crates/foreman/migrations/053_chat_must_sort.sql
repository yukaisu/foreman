-- 你在〔對話〕說的這則要不要有人分成「定了、還在談」這些（`said_sorted`）。之後說的都要：審查的 AI 逐句分，沒人分過的合併前會停下。
-- 升級前說的不用，免得正在做的工作換版後突然合不了；換日子時抄到新的那件，這一欄照抄。
ALTER TABLE chat ADD COLUMN must_sort INTEGER NOT NULL DEFAULT 1;
UPDATE chat SET must_sort = 0;
