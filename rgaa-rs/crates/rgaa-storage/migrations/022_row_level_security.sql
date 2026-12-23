-- Row Level Security (#1051, décision 33).
--
-- Defence in depth under the application's own `org_id` filters: even a query
-- that forgets its `WHERE org_id = ...` only sees the organization the
-- transaction declared with `SET LOCAL app.org_id` (see
-- `PostgresStorage::tenant_tx`).
--
-- Tables covered: audits, batches, client accounts, assets and the evidence
-- children of an audit (findings, checkpoints, bundle versions).
--
-- FORCE makes the policy bind the table owner too. A superuser or a role with
-- BYPASSRLS still bypasses it: the application role must have neither.
--
-- The setting is read with `missing_ok` and NULLIF so that an unscoped
-- transaction fails closed (zero rows, writes refused) instead of raising
-- `invalid input syntax for type uuid: ""` once the setting has been reset.
DO $$
DECLARE
    table_name TEXT;
BEGIN
    FOREACH table_name IN ARRAY ARRAY[
        'audits', 'findings', 'checkpoints', 'audit_bundle_versions',
        'audit_batches', 'comptes_clients', 'actifs'
    ] LOOP
        EXECUTE format('ALTER TABLE %I ENABLE ROW LEVEL SECURITY', table_name);
        EXECUTE format('ALTER TABLE %I FORCE ROW LEVEL SECURITY', table_name);
        EXECUTE format('DROP POLICY IF EXISTS tenant_isolation ON %I', table_name);
        EXECUTE format(
            'CREATE POLICY tenant_isolation ON %I USING (org_id = NULLIF(current_setting(''app.org_id'', true), '''')::uuid)',
            table_name
        );
    END LOOP;
END $$;
