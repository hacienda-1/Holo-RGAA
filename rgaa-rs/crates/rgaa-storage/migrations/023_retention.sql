-- Data retention (#1051, décision 34).
--
-- Audits and their evidence are kept 5 years unless the organization sets its
-- own duration. Batches and logs (12 months) and exports (90 days) are fixed.
ALTER TABLE organizations
    ADD COLUMN IF NOT EXISTS retention_audit_years INT NOT NULL DEFAULT 5
    CHECK (retention_audit_years > 0);

-- One row per organization and purge run, including runs that deleted nothing:
-- the journal proves the daily job ran. Not under RLS: it is written by the
-- purge job, which is not a tenant request.
CREATE TABLE retention_purges (
    id UUID PRIMARY KEY,
    org_id UUID NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    purged_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    audits BIGINT NOT NULL,
    preuves BIGINT NOT NULL,
    journaux BIGINT NOT NULL,
    batches BIGINT NOT NULL,
    exports BIGINT NOT NULL,
    audits_proteges BIGINT NOT NULL
);

CREATE INDEX retention_purges_org_purged_at ON retention_purges (org_id, purged_at DESC);
