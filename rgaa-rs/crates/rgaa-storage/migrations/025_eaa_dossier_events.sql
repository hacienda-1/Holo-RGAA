-- Append-only journal of EAA dossiers (#1053). No foreign key on purpose: the
-- journal outlives a purged dossier or a deleted account.
CREATE TABLE IF NOT EXISTS eaa_dossier_events (
    org_id UUID NOT NULL,
    compte_id UUID NOT NULL,
    dossier_id UUID NOT NULL,
    seq INTEGER NOT NULL,
    etat TEXT NOT NULL CHECK (etat IN ('propose', 'approuve', 'rejete', 'rouvert')),
    event JSONB NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (dossier_id, seq)
);

CREATE OR REPLACE FUNCTION eaa_dossier_events_append_only() RETURNS TRIGGER AS $$
BEGIN
    RAISE EXCEPTION 'eaa_dossier_events is append-only';
END $$ LANGUAGE plpgsql;

DROP TRIGGER IF EXISTS eaa_dossier_events_append_only ON eaa_dossier_events;
CREATE TRIGGER eaa_dossier_events_append_only
    BEFORE UPDATE OR DELETE OR TRUNCATE ON eaa_dossier_events
    FOR EACH STATEMENT EXECUTE FUNCTION eaa_dossier_events_append_only();
