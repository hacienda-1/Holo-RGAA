CREATE TABLE aeo_import_snapshots (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    org_id UUID NOT NULL,
    compte_id UUID NOT NULL,
    version_schema INTEGER NOT NULL CHECK (version_schema > 0),
    site TEXT NOT NULL,
    empreinte_sha256 TEXT NOT NULL CHECK (empreinte_sha256 ~ '^[0-9a-f]{64}$'),
    contenu_sha256 TEXT NOT NULL CHECK (contenu_sha256 ~ '^[0-9a-f]{64}$'),
    snapshot JSONB NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    FOREIGN KEY (org_id, compte_id) REFERENCES comptes_clients(org_id, id) ON DELETE CASCADE,
    UNIQUE (org_id, compte_id, contenu_sha256)
);

CREATE INDEX aeo_import_snapshots_org_compte_created
    ON aeo_import_snapshots (org_id, compte_id, created_at DESC);

ALTER TABLE aeo_import_snapshots ENABLE ROW LEVEL SECURITY;
ALTER TABLE aeo_import_snapshots FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant_isolation ON aeo_import_snapshots
    USING (org_id = NULLIF(current_setting('app.org_id', true), '')::uuid);

ALTER TABLE retention_purges
    ADD COLUMN snapshots_aeo BIGINT NOT NULL DEFAULT 0;
