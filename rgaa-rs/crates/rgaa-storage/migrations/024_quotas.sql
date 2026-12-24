-- Quotas par organisation (#1051, décision 35).
--
-- Les limites sont portées par le plan de l'organisation. NULL = illimité :
-- les organisations existantes ne changent pas de comportement tant qu'un
-- plan ne leur fixe pas de limite.
ALTER TABLE organizations ADD COLUMN IF NOT EXISTS quota_urls_mensuel BIGINT CHECK (quota_urls_mensuel > 0);
ALTER TABLE organizations ADD COLUMN IF NOT EXISTS quota_batches_simultanes INT CHECK (quota_batches_simultanes > 0);

-- Consommation mensuelle d'URL, par organisation et par mois civil (UTC).
-- Une ligne par organisation et par mois : le compteur n'est jamais recalculé
-- depuis `audit_batches`, dont les lignes expirent avant la fin du mois.
CREATE TABLE IF NOT EXISTS quota_usage (
    org_id UUID NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    mois DATE NOT NULL,
    urls BIGINT NOT NULL DEFAULT 0 CHECK (urls >= 0),
    PRIMARY KEY (org_id, mois)
);

ALTER TABLE quota_usage ENABLE ROW LEVEL SECURITY;
ALTER TABLE quota_usage FORCE ROW LEVEL SECURITY;
DROP POLICY IF EXISTS tenant_isolation ON quota_usage;
CREATE POLICY tenant_isolation ON quota_usage
    USING (org_id = NULLIF(current_setting('app.org_id', true), '')::uuid);
