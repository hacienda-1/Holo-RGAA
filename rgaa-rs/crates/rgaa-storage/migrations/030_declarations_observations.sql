-- Cross-domain observations bound to a declaration (#1058, #1043). They sit beside
-- the signed document and never feed its rates.
ALTER TABLE declarations ADD COLUMN observations JSONB NOT NULL DEFAULT '[]';
