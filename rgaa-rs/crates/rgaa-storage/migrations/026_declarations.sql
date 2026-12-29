-- Signed RGAA declarations (#1058, décisions 30 à 32). Only RGAA for now:
-- RGESN waits for the provenance contract (#1043), EAA stays a non-binding
-- dossier (#811).
CREATE TABLE declarations (
    id UUID PRIMARY KEY,
    org_id UUID NOT NULL,
    compte_id UUID NOT NULL,
    audit_id TEXT NOT NULL,
    type TEXT NOT NULL CHECK (type = 'rgaa'),
    version INT NOT NULL,
    referentiel TEXT NOT NULL,
    perimetre JSONB NOT NULL,
    exclusions JSONB NOT NULL,
    hash TEXT NOT NULL,
    html TEXT NOT NULL,
    signataire TEXT NOT NULL,
    signee_le TIMESTAMPTZ NOT NULL,
    expire_le TIMESTAMPTZ NOT NULL,
    invalidee_le TIMESTAMPTZ,
    revoquee_le TIMESTAMPTZ,
    motif_revocation TEXT,
    UNIQUE (org_id, compte_id, type, version),
    CONSTRAINT fk_declarations_compte FOREIGN KEY (org_id, compte_id)
        REFERENCES comptes_clients(org_id, id)
        ON DELETE CASCADE
);

CREATE INDEX declarations_org_audit ON declarations (org_id, audit_id);

ALTER TABLE declarations ENABLE ROW LEVEL SECURITY;
ALTER TABLE declarations FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant_isolation ON declarations
    USING (org_id = NULLIF(current_setting('app.org_id', true), '')::uuid);

-- Any evidence change invalidates the declaration, whatever wrote it, and
-- restoring the old content does not revive it.
CREATE FUNCTION invalider_declarations() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    UPDATE declarations SET invalidee_le = now()
    WHERE org_id = OLD.org_id AND audit_id = OLD.id AND invalidee_le IS NULL;
    RETURN NULL;
END $$;

CREATE TRIGGER audits_invalident_declarations_update
    AFTER UPDATE OF data ON audits
    FOR EACH ROW WHEN (OLD.data IS DISTINCT FROM NEW.data)
    EXECUTE FUNCTION invalider_declarations();

CREATE TRIGGER audits_invalident_declarations_delete
    AFTER DELETE ON audits
    FOR EACH ROW EXECUTE FUNCTION invalider_declarations();
