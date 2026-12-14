CREATE TABLE eaa_dossiers (
    id UUID PRIMARY KEY,
    org_id UUID NOT NULL,
    compte_id UUID NOT NULL,
    dossier JSONB NOT NULL,
    archive BYTEA NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    expires_at TIMESTAMPTZ NOT NULL,
    CONSTRAINT fk_eaa_dossiers_compte FOREIGN KEY (org_id, compte_id)
        REFERENCES comptes_clients(org_id, id)
        ON DELETE CASCADE
);

CREATE INDEX eaa_dossiers_org_compte_expiry
    ON eaa_dossiers (org_id, compte_id, expires_at);
CREATE INDEX eaa_dossiers_expiry ON eaa_dossiers (expires_at);
