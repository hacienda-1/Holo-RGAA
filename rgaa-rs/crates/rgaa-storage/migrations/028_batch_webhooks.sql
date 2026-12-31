-- Webhook de fin de lot par organisation (#168).
--
-- NULL = pas de webhook : les organisations existantes ne changent pas de
-- comportement. URL et secret vont ensemble (la signature n'a de sens qu'avec
-- les deux). Le secret est lu côté serveur uniquement pour signer ; il n'est
-- jamais renvoyé par l'API.
ALTER TABLE organizations ADD COLUMN IF NOT EXISTS webhook_url TEXT;
ALTER TABLE organizations ADD COLUMN IF NOT EXISTS webhook_secret TEXT;
ALTER TABLE organizations DROP CONSTRAINT IF EXISTS organizations_webhook_complet;
ALTER TABLE organizations ADD CONSTRAINT organizations_webhook_complet
    CHECK ((webhook_url IS NULL) = (webhook_secret IS NULL));
