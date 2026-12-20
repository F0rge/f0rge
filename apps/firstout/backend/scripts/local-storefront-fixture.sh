#!/usr/bin/env bash
# Seeds or serves a disposable Firstout for the local checkout walkthrough. Recipe:
# apps/storefront/docs/catalogue-checkout-verification.md
#   scripts/local-storefront-fixture.sh seed|serve <state-dir>
# Optional: FIXTURE_DATABASE (firstout_checkout_*), FIXTURE_POSTGRES_PORT, FIXTURE_API_PORT.
# Needs cargo and psql. Every program gets only the settings below: nothing is inherited, so no
# provider (Clerk, bucket, mail, payments) can be reached.
set -euo pipefail

fail() { echo "$*" >&2; exit 2; }
command=${1:-} state=${2:-}
[[ $command == seed || $command == serve ]] && [[ -n $state ]] || fail "usage: $0 seed|serve <state-dir>"
database=${FIXTURE_DATABASE:-firstout_checkout_local}
address=127.0.0.1:${FIXTURE_POSTGRES_PORT:-15433}
api_port=${FIXTURE_API_PORT:-18003}
[[ $database =~ ^firstout_checkout_[a-z0-9_]+$ ]] || fail "Only disposable firstout_checkout_* databases are allowed"

backend=$(cd "$(dirname "$0")/.." && pwd)
mkdir -p "$state" && state=$(cd "$state" && pwd)
# The programs read .env in the working directory.
[[ ! -e $state/.env ]] || fail "The state directory must not contain a .env file"
(cd "$backend" && cargo build --locked --bins)
programs=$(cd "$backend" && cargo metadata --locked --no-deps --format-version 1 | sed -E 's/.*"target_directory":"([^"]*)".*/\1/')/debug
cd "$state"

owner=postgresql://firstout:local-only-firstout@$address/$database
settings=(
  PATH=/usr/bin:/bin HOME="$state" STORAGE_DIR="$state/storage" PORT="$api_port"
  DATABASE_URL="postgresql://firstout_checkout_runtime:local-only-runtime@$address/$database"
  TENANT_ISOLATION_MODE=enforced FRONTEND_PROXY_SECRET=local-checkout-proxy-secret
  SEED_OWNER_EMAIL=owner@example.com SEED_OWNER_PASSWORD=local-only-checkout-owner
)

if [[ $command == serve ]]; then
  [[ -f $state/fixture.json ]] || fail "Run seed first"
  company=$(sed -E 's/.*"company_id" *: *"([^"]*)".*/\1/' fixture.json)
  exec env -i "${settings[@]}" OPS_COMMERCE_COMPANY_ID="$company" OPS_COMMERCE_TOKEN=local-checkout-machine-token \
    OPS_COMMERCE_ALLOWED_HOST=127.0.0.1 "$programs/firstout-backend"
fi

sql() { psql "$owner" --no-psqlrc --quiet --tuples-only --no-align --set ON_ERROR_STOP=1 "$@"; }
tables=$(sql -c "SELECT count(*) FROM pg_tables WHERE schemaname = 'public'")
[[ $tables == 0 ]] || fail "The fixture needs an empty disposable database"
env -i DATABASE_URL="$owner" "$programs/release" --schema-only
sql <<'SQL'
DO $$ BEGIN
  IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'firstout_checkout_runtime') THEN
    CREATE ROLE firstout_checkout_runtime LOGIN PASSWORD 'local-only-runtime' NOSUPERUSER NOBYPASSRLS;
  END IF;
END $$;
GRANT USAGE ON SCHEMA public TO firstout_checkout_runtime;
GRANT SELECT, INSERT, UPDATE, DELETE ON ALL TABLES IN SCHEMA public TO firstout_checkout_runtime;
REVOKE INSERT, UPDATE, DELETE ON __diesel_schema_migrations FROM firstout_checkout_runtime;
GRANT USAGE, SELECT ON ALL SEQUENCES IN SCHEMA public TO firstout_checkout_runtime;
SQL
sql > fixture.json <<'SQL'
WITH team AS (SELECT id FROM teams),
sku AS (
  INSERT INTO skus (id, team_id, our_ref, our_barcode, name, design, fabric, retail_ex_vat, storefront_published, created_at, updated_at)
  SELECT gen_random_uuid(), id, 'LOCAL-CHECKOUT-SOFA', 'LOCAL-CHECKOUT-SOFA', 'Local checkout fixture sofa',
         'Local checkout fixture', 'Synthetic sand', 1000.00, true, now(), now() FROM team
  RETURNING id, team_id, our_ref
),
on_hand AS (
  INSERT INTO location_stock (id, team_id, sku_id, location_id, on_hand, unit_cost_zar, created_at, updated_at)
  SELECT gen_random_uuid(), sku.team_id, sku.id, locations.id, 50, 400.00, now(), now()
  FROM sku JOIN locations ON locations.team_id = sku.team_id AND locations.name = 'Kramerville'
),
on_order AS (
  INSERT INTO sku_stock (id, team_id, sku_id, on_order, created_at, updated_at)
  SELECT gen_random_uuid(), team_id, id, 0, now(), now() FROM sku
)
SELECT json_build_object('company_id', team_id, 'sku_id', id, 'sku', our_ref) FROM sku;
SQL
env -i "${settings[@]}" MIGRATION_DATABASE_URL="$owner" "$programs/operator" tenant-cutover activate
cat > commerce.env <<ENV
FIRSTOUT_OPS_URL=http://127.0.0.1:$api_port/api/v1/ops-commerce/v1
FIRSTOUT_OPS_COMPANY_ID=$(sed -E 's/.*"company_id" *: *"([^"]*)".*/\1/' fixture.json)
FIRSTOUT_OPS_TOKEN=local-checkout-machine-token
ENV
echo "Created one synthetic published SKU; integration settings: $state/commerce.env"
