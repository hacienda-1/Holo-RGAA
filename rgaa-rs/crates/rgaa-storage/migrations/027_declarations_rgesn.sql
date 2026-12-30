-- RGESN declarations (#1058, décision 31): same table, same invalidation trigger.
ALTER TABLE declarations DROP CONSTRAINT declarations_type_check;
ALTER TABLE declarations ADD CONSTRAINT declarations_type_check CHECK (type IN ('rgaa', 'rgesn'));
