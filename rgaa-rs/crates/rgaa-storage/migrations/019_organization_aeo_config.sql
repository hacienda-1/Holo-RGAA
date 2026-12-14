-- AEO cross-check setup is isolated per agency. Draft data cannot produce
-- recommendations: the API validates the TOML and requires a reviewed offer
-- and lever before setting `enabled`.
CREATE TABLE organization_aeo_config (
    org_id UUID PRIMARY KEY REFERENCES organizations(id) ON DELETE CASCADE,
    enabled BOOLEAN NOT NULL DEFAULT FALSE,
    offre_id TEXT,
    levier_id TEXT,
    regles_toml TEXT,
    catalogue_toml TEXT,
    leviers_toml TEXT,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CHECK (regles_toml IS NULL OR octet_length(regles_toml) <= 1048576),
    CHECK (catalogue_toml IS NULL OR octet_length(catalogue_toml) <= 1048576),
    CHECK (leviers_toml IS NULL OR octet_length(leviers_toml) <= 1048576)
);
