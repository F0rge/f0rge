-- Firstout baseline: the schema and reference rows of Alembic head 153_home_page.
-- Generated from a database built by app/commands/release_migrate.py; see db/README.md.
-- Roles, grants and ENABLE/FORCE ROW LEVEL SECURITY are release steps, not part of this file.

CREATE EXTENSION IF NOT EXISTS citext WITH SCHEMA public;

CREATE EXTENSION IF NOT EXISTS pg_trgm WITH SCHEMA public;

CREATE FUNCTION public.firstout_guard_invitation_approval() RETURNS trigger
    LANGUAGE plpgsql
    SET search_path TO 'pg_catalog', 'public'
    AS $$
        BEGIN
            -- Older images can write the old row shape, but cannot issue an approval.
            IF NEW.status = 'pending' AND NEW.approved_keys IS NULL THEN
                NEW.status := 'revoked';
            END IF;
            IF NEW.status = 'accepted' THEN
                IF TG_OP = 'UPDATE' AND OLD.status = 'accepted' THEN
                    RETURN NEW;
                END IF;
                IF NEW.approved_keys IS NULL
                    OR current_setting('firstout.invitation_approval_writer', true) IS DISTINCT FROM '1'
                THEN
                    RAISE EXCEPTION USING
                        ERRCODE = '23514',
                        MESSAGE = 'Staff invitation acceptance requires a current Firstout approval',
                        CONSTRAINT = 'firstout_invitation_approval_guard';
                END IF;
            END IF;
            RETURN NEW;
        END;
        $$;

CREATE FUNCTION public.firstout_guard_kit_rollback() RETURNS trigger
    LANGUAGE plpgsql
    SET search_path TO 'pg_catalog', 'public'
    AS $$
        DECLARE
            protected boolean := false;
            invoice uuid;
            order_line uuid;
            layby uuid;
        BEGIN
            -- Capability of the running code, not an authorisation bypass.
            -- It is set locally in each snapshot-aware backend transaction.
            IF current_setting('firstout.kit_snapshot_writer', true) = '1' THEN
                RETURN NEW;
            END IF;

            CASE TG_TABLE_NAME
            WHEN 'sales_orders' THEN
                protected := (
                    (NEW.status IS DISTINCT FROM OLD.status
                        AND NEW.status IN ('cancelled', 'invoiced'))
                    OR NEW.invoice_id IS DISTINCT FROM OLD.invoice_id
                    OR NEW.hold_stock IS DISTINCT FROM OLD.hold_stock
                    OR NEW.location_id IS DISTINCT FROM OLD.location_id
                ) AND EXISTS (
                    SELECT 1 FROM sales_order_lines sol
                    WHERE sol.team_id = NEW.team_id AND sol.sales_order_id = NEW.id
                        AND (sol.kit_hold IS NOT NULL OR EXISTS (
                            SELECT 1 FROM picks p
                            WHERE p.team_id = sol.team_id AND p.sales_order_line_id = sol.id
                                AND p.kit_sku_id IS NOT NULL AND p.status IN ('picking', 'staged')
                        ))
                );
            WHEN 'sales_order_lines' THEN
                protected := OLD.kit_hold IS NOT NULL AND (
                    NEW.held_qty IS DISTINCT FROM OLD.held_qty
                    OR NEW.hold_location_id IS DISTINCT FROM OLD.hold_location_id
                    OR NEW.hold_unit_cost_zar IS DISTINCT FROM OLD.hold_unit_cost_zar
                );
            WHEN 'laybys' THEN
                protected := (
                    (NEW.status IS DISTINCT FROM OLD.status
                        AND NEW.status IN ('cancelled', 'completed'))
                    OR NEW.invoice_id IS DISTINCT FROM OLD.invoice_id
                ) AND (
                    EXISTS (
                        SELECT 1 FROM layby_lines
                        WHERE team_id = NEW.team_id AND layby_id = NEW.id AND kit_hold IS NOT NULL
                    )
                    OR EXISTS (
                        SELECT 1 FROM picks p
                        WHERE p.team_id = NEW.team_id AND p.source_type = 'layby'
                            AND p.source_id = NEW.id AND p.kit_sku_id IS NOT NULL
                            AND p.status IN ('picking', 'staged')
                    )
                );
            WHEN 'picks' THEN
                IF TG_OP = 'UPDATE' THEN
                    -- The old till would link this without consuming its components.
                    protected := NEW.source_type = 'till' AND NEW.kit_sku_id IS NOT NULL
                        AND OLD.invoice_id IS NULL AND NEW.invoice_id IS NOT NULL;
                END IF;
                invoice := NEW.invoice_id;
                order_line := NEW.sales_order_line_id;
                IF NEW.source_type = 'layby' THEN
                    layby := NEW.source_id;
                END IF;
            WHEN 'transfers' THEN
                SELECT p.invoice_id, p.sales_order_line_id,
                       CASE WHEN p.source_type = 'layby' THEN p.source_id END
                INTO invoice, order_line, layby
                FROM picks p
                WHERE p.team_id = NEW.team_id AND p.id = NEW.pick_id;
            WHEN 'deliveries' THEN
                invoice := NEW.invoice_id;
                layby := NEW.layby_id;
                protected := EXISTS (
                    SELECT 1 FROM sales_order_lines
                    WHERE team_id = NEW.team_id AND sales_order_id = NEW.sales_order_id
                        AND kit_hold IS NOT NULL
                );
            WHEN 'stock_return_lines' THEN
                protected := EXISTS (
                    SELECT 1 FROM invoice_lines il
                    JOIN stock_returns sr ON sr.team_id = il.team_id AND sr.invoice_id = il.invoice_id
                    WHERE il.team_id = NEW.team_id AND il.id = NEW.invoice_line_id
                        AND sr.id = NEW.return_id AND sr.disposition = 'restock'
                        AND il.kit_fulfillment IS NOT NULL
                );
            WHEN 'stock_returns' THEN
                protected := NEW.disposition = 'restock' AND NEW.status = 'completed' AND EXISTS (
                    SELECT 1 FROM stock_return_lines srl
                    JOIN invoice_lines il ON il.team_id = srl.team_id AND il.id = srl.invoice_line_id
                    WHERE srl.team_id = NEW.team_id AND srl.return_id = NEW.id
                        AND il.kit_fulfillment IS NOT NULL
                );
            END CASE;

            IF protected
                OR (invoice IS NOT NULL AND EXISTS (
                    SELECT 1 FROM invoice_lines
                    WHERE team_id = NEW.team_id AND invoice_id = invoice
                        AND kit_fulfillment IS NOT NULL
                ))
                OR (order_line IS NOT NULL AND EXISTS (
                    SELECT 1 FROM sales_order_lines
                    WHERE team_id = NEW.team_id AND id = order_line AND kit_hold IS NOT NULL
                ))
                OR (layby IS NOT NULL AND EXISTS (
                    SELECT 1 FROM layby_lines
                    WHERE team_id = NEW.team_id AND layby_id = layby AND kit_hold IS NOT NULL
                ))
            THEN
                RAISE EXCEPTION USING
                    ERRCODE = '23514',
                    MESSAGE = 'Kit stock history requires a compatible Firstout release',
                    CONSTRAINT = 'firstout_kit_rollback_guard';
            END IF;
            RETURN NEW;
        END;
        $$;

CREATE FUNCTION public.mark_stock_reservation_change() RETURNS trigger
    LANGUAGE plpgsql
    AS $$
BEGIN
    IF TG_OP IN ('UPDATE', 'DELETE') THEN
        INSERT INTO stock_reservation_changes (team_id, sku_id, changed_at)
        VALUES (OLD.team_id, OLD.sku_id, clock_timestamp())
        ON CONFLICT (team_id, sku_id) DO UPDATE SET changed_at = EXCLUDED.changed_at;
    END IF;
    IF TG_OP IN ('INSERT', 'UPDATE') THEN
        INSERT INTO stock_reservation_changes (team_id, sku_id, changed_at)
        VALUES (NEW.team_id, NEW.sku_id, clock_timestamp())
        ON CONFLICT (team_id, sku_id) DO UPDATE SET changed_at = EXCLUDED.changed_at;
    END IF;
    RETURN NULL;
END;
$$;

CREATE TABLE public.accounts (
    id uuid NOT NULL,
    code character varying(16) NOT NULL,
    name character varying(255) NOT NULL,
    type character varying(32) NOT NULL,
    is_system boolean DEFAULT false NOT NULL,
    is_archived boolean DEFAULT false NOT NULL,
    created_at timestamp without time zone NOT NULL,
    updated_at timestamp without time zone NOT NULL,
    tax_treatment character varying(16) DEFAULT 'none'::character varying NOT NULL,
    is_bank boolean DEFAULT false NOT NULL,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL,
    CONSTRAINT ck_accounts_tax_treatment CHECK ((tax_treatment IN ('none', 'vat15'))),
    CONSTRAINT ck_accounts_type CHECK ((type IN ('asset', 'liability', 'income', 'expense', 'equity')))
);

CREATE TABLE public.archive_credit_note_lines (
    id uuid NOT NULL,
    created_at timestamp without time zone NOT NULL,
    updated_at timestamp without time zone NOT NULL,
    credit_note_id uuid NOT NULL,
    sku_id uuid,
    sku_code character varying(128),
    description text NOT NULL,
    qty numeric(14,4) NOT NULL,
    ex_vat numeric(14,2) NOT NULL,
    vat_amount numeric(16,4) NOT NULL,
    inc_vat numeric(16,4) NOT NULL,
    sort_order integer DEFAULT 0 NOT NULL,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL
);

CREATE TABLE public.archive_credit_notes (
    id uuid NOT NULL,
    created_at timestamp without time zone NOT NULL,
    updated_at timestamp without time zone NOT NULL,
    document_number character varying(64) NOT NULL,
    customer_id uuid,
    issue_date date NOT NULL,
    subtotal_ex_vat numeric(14,2) NOT NULL,
    vat_amount numeric(16,4) NOT NULL,
    total_inc_vat numeric(16,4) NOT NULL,
    source character varying(32) DEFAULT 'cin7'::character varying NOT NULL,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL,
    cin7_source_payload jsonb
);

CREATE TABLE public.bank_import_line_allocations (
    id uuid NOT NULL,
    created_at timestamp without time zone NOT NULL,
    updated_at timestamp without time zone NOT NULL,
    line_id uuid NOT NULL,
    payment_id uuid NOT NULL,
    amount_zar numeric(14,2) NOT NULL,
    document_number character varying(128) NOT NULL,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL
);

CREATE TABLE public.bank_import_lines (
    id uuid NOT NULL,
    import_id uuid NOT NULL,
    transaction_date date NOT NULL,
    description character varying(512) NOT NULL,
    reference character varying(128),
    amount_zar numeric(14,2) NOT NULL,
    matched_payment_id uuid,
    created_at timestamp without time zone NOT NULL,
    updated_at timestamp without time zone NOT NULL,
    matched_journal_id uuid,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL,
    excluded_at timestamp with time zone,
    CONSTRAINT ck_bank_import_line_exclusion CHECK (((excluded_at IS NULL) OR ((matched_payment_id IS NULL) AND (matched_journal_id IS NULL))))
);

CREATE TABLE public.bank_imports (
    id uuid NOT NULL,
    filename character varying(255) NOT NULL,
    line_count integer DEFAULT 0 NOT NULL,
    created_at timestamp without time zone NOT NULL,
    updated_at timestamp without time zone NOT NULL,
    account_id uuid NOT NULL,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL,
    closing_balance_zar numeric(14,2),
    closing_date date,
    CONSTRAINT ck_bank_import_closing_balance CHECK (((closing_balance_zar IS NULL) = (closing_date IS NULL)))
);

CREATE TABLE public.bank_rules (
    id uuid NOT NULL,
    bank_account_id uuid NOT NULL,
    pattern character varying(128) NOT NULL,
    target_account_id uuid NOT NULL,
    is_active boolean DEFAULT true NOT NULL,
    created_at timestamp without time zone NOT NULL,
    updated_at timestamp without time zone NOT NULL,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL
);

CREATE TABLE public.bill_attachments (
    id uuid NOT NULL,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL,
    bill_id uuid NOT NULL,
    storage_key character varying(512) NOT NULL,
    filename character varying(255) NOT NULL,
    content_type character varying(128) NOT NULL,
    uploaded_at timestamp with time zone DEFAULT now() NOT NULL,
    uploaded_by_id uuid
);

CREATE TABLE public.bill_lines (
    id uuid NOT NULL,
    bill_id uuid NOT NULL,
    description character varying(512) NOT NULL,
    qty numeric(14,4) NOT NULL,
    unit_amount numeric(14,2) NOT NULL,
    amount_foreign numeric(14,2) NOT NULL,
    sort_order integer DEFAULT 0 NOT NULL,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL,
    account_code character varying(16) DEFAULT '1300'::character varying NOT NULL,
    vat_rate numeric(6,4),
    amount_vat numeric(14,2) DEFAULT 0 NOT NULL
);

CREATE TABLE public.bills (
    id uuid NOT NULL,
    bill_number character varying(128) NOT NULL,
    supplier_id uuid NOT NULL,
    supplier_ref character varying(128) NOT NULL,
    issue_date date NOT NULL,
    currency character varying(8) NOT NULL,
    fx_to_zar numeric(14,6) NOT NULL,
    amount_foreign numeric(14,2) NOT NULL,
    amount_zar numeric(14,2) NOT NULL,
    amount_paid_zar numeric(14,2) DEFAULT 0 NOT NULL,
    pdf_storage_key character varying(512),
    created_at timestamp without time zone NOT NULL,
    updated_at timestamp without time zone NOT NULL,
    is_archive boolean DEFAULT false NOT NULL,
    fx_rate_known boolean DEFAULT true NOT NULL,
    payment_status character varying(32) DEFAULT 'unpaid'::character varying NOT NULL,
    amount_paid_foreign numeric(14,2) DEFAULT '0'::numeric NOT NULL,
    purchase_order_id uuid,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL,
    cin7_source_payload jsonb,
    due_date date,
    approval_status character varying(32) DEFAULT 'approved'::character varying NOT NULL,
    archived_at timestamp with time zone,
    archived_by_id uuid,
    notes text,
    voided_at timestamp with time zone,
    voided_by_id uuid,
    CONSTRAINT ck_bills_approval_status CHECK ((approval_status IN ('draft', 'awaiting_approval', 'approved')))
);

CREATE TABLE public.bin_stock (
    id uuid NOT NULL,
    sku_id uuid NOT NULL,
    bin_id uuid NOT NULL,
    on_hand numeric(14,4) DEFAULT 0 NOT NULL,
    created_at timestamp without time zone NOT NULL,
    updated_at timestamp without time zone NOT NULL,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL,
    CONSTRAINT ck_bin_stock_on_hand CHECK ((on_hand >= (0)::numeric))
);

CREATE TABLE public.books_events (
    id uuid NOT NULL,
    document_type character varying(32) NOT NULL,
    document_id uuid NOT NULL,
    action character varying(32) NOT NULL,
    actor_user_id uuid,
    note character varying(512),
    created_at timestamp without time zone NOT NULL,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL,
    CONSTRAINT ck_books_events_action CHECK ((action IN ('created', 'posted', 'voided', 'updated'))),
    CONSTRAINT ck_books_events_document_type CHECK ((document_type IN ('invoice', 'bill', 'payment', 'journal', 'bank_import')))
);

CREATE TABLE public.books_period_events (
    id uuid NOT NULL,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL,
    period_id uuid NOT NULL,
    action character varying(32) NOT NULL,
    actor_user_id uuid,
    reason character varying(512),
    created_at timestamp without time zone,
    CONSTRAINT ck_books_period_events_action CHECK ((action IN ('lock', 'reopen')))
);

CREATE TABLE public.books_periods (
    id uuid NOT NULL,
    period_from date NOT NULL,
    period_to date NOT NULL,
    status character varying(32) DEFAULT 'open'::character varying NOT NULL,
    locked_at timestamp without time zone,
    locked_by_user_id uuid,
    reopen_reason character varying(512),
    created_at timestamp without time zone NOT NULL,
    updated_at timestamp without time zone NOT NULL,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL,
    CONSTRAINT ck_books_periods_period_range CHECK ((period_from <= period_to)),
    CONSTRAINT ck_books_periods_status CHECK ((status IN ('open', 'locked')))
);

CREATE TABLE public.category_account_maps (
    id uuid NOT NULL,
    category character varying(64) NOT NULL,
    sales_code character varying(16) NOT NULL,
    cogs_code character varying(16) NOT NULL,
    stock_adj_code character varying(16) NOT NULL,
    count_var_code character varying(16) NOT NULL,
    created_at timestamp without time zone NOT NULL,
    updated_at timestamp without time zone NOT NULL,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL
);

CREATE TABLE public.cin7_import_runs (
    id uuid NOT NULL,
    created_at timestamp without time zone NOT NULL,
    updated_at timestamp without time zone NOT NULL,
    user_id uuid NOT NULL,
    user_email character varying(255) NOT NULL,
    file_sha256 character varying(64) NOT NULL,
    file_name character varying(255) NOT NULL,
    storage_key text,
    mode character varying(16) NOT NULL,
    status character varying(16) NOT NULL,
    dry_run_id uuid,
    finished_at timestamp without time zone,
    summary jsonb DEFAULT '{}'::jsonb NOT NULL,
    warnings jsonb DEFAULT '[]'::jsonb NOT NULL,
    errors jsonb DEFAULT '[]'::jsonb NOT NULL,
    warning_count integer DEFAULT 0 NOT NULL,
    error_count integer DEFAULT 0 NOT NULL,
    barcode_replacements jsonb DEFAULT '[]'::jsonb NOT NULL,
    active_lock boolean,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL,
    CONSTRAINT ck_cin7_import_runs_mode CHECK ((mode IN ('dry_run', 'commit'))),
    CONSTRAINT ck_cin7_import_runs_status CHECK ((status IN ('queued', 'running', 'completed', 'failed')))
);

CREATE TABLE public.clerk_webhook_events (
    svix_id character varying(255) NOT NULL,
    event_type character varying(128) NOT NULL,
    created_at timestamp without time zone NOT NULL,
    updated_at timestamp without time zone NOT NULL
);

CREATE TABLE public.comms_messages (
    id uuid NOT NULL,
    created_at timestamp without time zone NOT NULL,
    sent_at timestamp without time zone,
    channel character varying(32) NOT NULL,
    provider character varying(32) NOT NULL,
    document_type character varying(32) NOT NULL,
    document_id uuid NOT NULL,
    to_address character varying(255) NOT NULL,
    from_identity character varying(255) DEFAULT ''::character varying NOT NULL,
    status character varying(32) NOT NULL,
    provider_message_id character varying(255),
    error character varying(2000),
    actor_user_id uuid,
    body_preview text,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL,
    CONSTRAINT ck_comms_messages_channel CHECK ((channel IN ('email', 'whatsapp'))),
    CONSTRAINT ck_comms_messages_document_type CHECK ((document_type IN ('invoice', 'credit_note', 'layby', 'payment_reminder'))),
    CONSTRAINT ck_comms_messages_provider CHECK ((provider IN ('smtp', 'whatsapp_click', 'whatsapp_cloud'))),
    CONSTRAINT ck_comms_messages_status CHECK ((status IN ('pending', 'sent', 'failed', 'opened')))
);

CREATE TABLE public.credit_notes (
    id uuid NOT NULL,
    credit_note_number character varying(32) NOT NULL,
    invoice_id uuid NOT NULL,
    reason text,
    issue_date date NOT NULL,
    subtotal_ex_vat numeric(14,2) NOT NULL,
    vat_amount numeric(14,2) NOT NULL,
    total_inc_vat numeric(14,2) NOT NULL,
    created_at timestamp without time zone NOT NULL,
    updated_at timestamp without time zone NOT NULL,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL,
    vat_rate numeric(5,4) DEFAULT 0.15 NOT NULL
);

CREATE TABLE public.customer_addresses (
    id uuid NOT NULL,
    created_at timestamp without time zone NOT NULL,
    updated_at timestamp without time zone NOT NULL,
    customer_id uuid NOT NULL,
    natural_key character varying(64) NOT NULL,
    address_type character varying(32),
    is_default boolean DEFAULT false NOT NULL,
    line1 text,
    line2 text,
    city character varying(128),
    state character varying(128),
    postcode character varying(32),
    country character varying(128),
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL
);

CREATE TABLE public.customer_contacts (
    id uuid NOT NULL,
    created_at timestamp without time zone NOT NULL,
    updated_at timestamp without time zone NOT NULL,
    customer_id uuid NOT NULL,
    natural_key character varying(64) NOT NULL,
    name character varying(255),
    job_title character varying(255),
    phone character varying(64),
    mobile character varying(64),
    fax character varying(64),
    email character varying(255),
    website character varying(255),
    comment text,
    is_default boolean DEFAULT false NOT NULL,
    include_in_emails boolean DEFAULT false NOT NULL,
    marketing_consent character varying(64),
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL
);

CREATE TABLE public.customer_portal_users (
    id uuid NOT NULL,
    created_at timestamp without time zone NOT NULL,
    updated_at timestamp without time zone NOT NULL,
    customer_id uuid NOT NULL,
    email character varying(255) NOT NULL,
    password_hash character varying(255) NOT NULL,
    is_disabled boolean NOT NULL,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL
);

CREATE TABLE public.customers (
    id uuid NOT NULL,
    name character varying(255) NOT NULL,
    email character varying(255),
    vat_number character varying(64),
    billing_address text,
    created_at timestamp without time zone NOT NULL,
    updated_at timestamp without time zone NOT NULL,
    customer_type character varying(32) DEFAULT 'retail'::character varying NOT NULL,
    price_tier character varying(64) DEFAULT 'standard'::character varying NOT NULL,
    phone character varying(32),
    credit_limit numeric(14,2),
    on_hold boolean DEFAULT false NOT NULL,
    on_hold_reason character varying(512),
    payment_terms_days integer,
    price_list_id uuid,
    phone_national character varying(32) GENERATED ALWAYS AS (
CASE
    WHEN ((phone IS NULL) OR (btrim((phone)::text) = ''::text)) THEN NULL::text
    ELSE NULLIF(regexp_replace(
    CASE
        WHEN ("left"(regexp_replace((phone)::text, '[^0-9]'::text, ''::text, 'g'::text), 4) = '0027'::text) THEN SUBSTRING(regexp_replace((phone)::text, '[^0-9]'::text, ''::text, 'g'::text) FROM 5)
        WHEN (("left"(regexp_replace((phone)::text, '[^0-9]'::text, ''::text, 'g'::text), 2) = '27'::text) AND (length(regexp_replace((phone)::text, '[^0-9]'::text, ''::text, 'g'::text)) >= 11)) THEN SUBSTRING(regexp_replace((phone)::text, '[^0-9]'::text, ''::text, 'g'::text) FROM 3)
        ELSE regexp_replace((phone)::text, '[^0-9]'::text, ''::text, 'g'::text)
    END, '^0'::text, ''::text), ''::text)
END) STORED,
    payment_reminders_opt_out boolean DEFAULT false NOT NULL,
    price_classification character varying(32) DEFAULT 'Retail'::character varying NOT NULL,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL,
    is_archived boolean DEFAULT false NOT NULL,
    CONSTRAINT ck_customers_customer_type CHECK ((customer_type IN ('retail', 'trade'))),
    CONSTRAINT ck_customers_price_classification CHECK ((price_classification IN ('Stockist', 'Wholesale', 'Decorator', 'Retail')))
);

CREATE TABLE public.deliveries (
    id uuid NOT NULL,
    delivery_number text NOT NULL,
    source_type character varying(32) NOT NULL,
    invoice_id uuid,
    layby_id uuid,
    location_id uuid NOT NULL,
    status character varying(32) NOT NULL,
    delivery_date date,
    notes text,
    created_by_user_id uuid NOT NULL,
    created_at timestamp without time zone NOT NULL,
    updated_at timestamp without time zone NOT NULL,
    sales_order_id uuid,
    carton_count integer,
    loaded_at timestamp without time zone,
    tracking_number text,
    carrier text,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL,
    CONSTRAINT ck_deliveries_source CHECK (((((source_type)::text = 'invoice'::text) AND (invoice_id IS NOT NULL) AND (layby_id IS NULL) AND (sales_order_id IS NULL)) OR (((source_type)::text = 'layby'::text) AND (layby_id IS NOT NULL) AND (invoice_id IS NULL) AND (sales_order_id IS NULL)) OR (((source_type)::text = 'sales_order'::text) AND (sales_order_id IS NOT NULL) AND (invoice_id IS NULL) AND (layby_id IS NULL)))),
    CONSTRAINT ck_deliveries_status CHECK ((status IN ('draft', 'packed', 'loaded', 'delivered', 'cancelled')))
);

CREATE TABLE public.delivery_lines (
    id uuid NOT NULL,
    delivery_id uuid NOT NULL,
    sku_id uuid,
    description text NOT NULL,
    qty integer NOT NULL,
    sort_order integer NOT NULL,
    created_at timestamp without time zone NOT NULL,
    updated_at timestamp without time zone NOT NULL,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL,
    CONSTRAINT ck_delivery_lines_qty CHECK ((qty > 0))
);

CREATE TABLE public.document_sequences (
    id uuid NOT NULL,
    team_id uuid NOT NULL,
    doc_type character varying(32) NOT NULL,
    prefix character varying(16) NOT NULL,
    padding integer DEFAULT 4 NOT NULL,
    next_value bigint NOT NULL,
    created_at timestamp without time zone NOT NULL,
    updated_at timestamp without time zone NOT NULL
);

CREATE TABLE public.held_sale_operations (
    id uuid NOT NULL,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL,
    location_id uuid NOT NULL,
    actor_id uuid NOT NULL,
    operation_id uuid NOT NULL,
    action character varying(12) NOT NULL,
    request_hash character varying(64) NOT NULL,
    held_sale_id uuid NOT NULL,
    held_current_id uuid,
    expires_at timestamp with time zone NOT NULL
);

CREATE TABLE public.held_sales (
    id uuid NOT NULL,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL,
    location_id uuid NOT NULL,
    customer_id uuid,
    customer_name character varying(255) NOT NULL,
    held_by_name character varying(255) NOT NULL,
    held_at timestamp with time zone DEFAULT now() NOT NULL,
    version integer DEFAULT 1 NOT NULL,
    note character varying(500),
    estimated_total_inc_vat numeric(24,2),
    pick_id uuid,
    linked_pick_ids jsonb NOT NULL,
    lines jsonb NOT NULL,
    expires_at timestamp with time zone DEFAULT (now() + '03:00:00'::interval) NOT NULL,
    note_printed text,
    note_internal text,
    sales_staff_id uuid,
    quote_id uuid,
    CONSTRAINT ck_held_sales_version CHECK ((version >= 1))
);

CREATE TABLE public.home_layouts (
    id uuid NOT NULL,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL,
    user_id uuid NOT NULL,
    widgets jsonb,
    running_low jsonb NOT NULL,
    created_at timestamp without time zone NOT NULL,
    updated_at timestamp without time zone NOT NULL
);

CREATE TABLE public.invoice_lines (
    id uuid NOT NULL,
    invoice_id uuid NOT NULL,
    description character varying(512) NOT NULL,
    qty integer NOT NULL,
    unit_ex_vat numeric(14,2) NOT NULL,
    ex_vat numeric(14,2) NOT NULL,
    inc_vat numeric(16,4) NOT NULL,
    vat_amount numeric(16,4) NOT NULL,
    sort_order integer DEFAULT 0 NOT NULL,
    sku_id uuid,
    price_warning text,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL,
    till_no_stock_required boolean DEFAULT false NOT NULL,
    exclude_from_commission boolean DEFAULT false NOT NULL,
    unit_cost_zar numeric(18,4),
    discount_percent numeric(5,2),
    kit_fulfillment jsonb
);

CREATE TABLE public.journal_entries (
    id uuid NOT NULL,
    document_type character varying(32) NOT NULL,
    document_id uuid NOT NULL,
    memo character varying(512),
    created_at timestamp without time zone DEFAULT now() NOT NULL,
    status character varying(32) DEFAULT 'posted'::character varying NOT NULL,
    entry_date date DEFAULT CURRENT_DATE NOT NULL,
    source character varying(64),
    journal_number character varying(32),
    voided_by_id uuid,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL,
    CONSTRAINT ck_journal_entries_document_type CHECK ((document_type IN ('invoice', 'credit_note', 'bill', 'payment', 'stock_adjustment', 'manual'))),
    CONSTRAINT ck_journal_entries_status CHECK ((status IN ('draft', 'posted', 'voided')))
);

CREATE TABLE public.journal_lines (
    id uuid NOT NULL,
    entry_id uuid NOT NULL,
    account_id uuid NOT NULL,
    debit_zar numeric(14,2) NOT NULL,
    credit_zar numeric(14,2) NOT NULL,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL,
    CONSTRAINT ck_journal_lines_debit_or_credit CHECK ((((debit_zar > (0)::numeric) AND (credit_zar = (0)::numeric)) OR ((credit_zar > (0)::numeric) AND (debit_zar = (0)::numeric))))
);

CREATE TABLE public.landing_bills (
    id uuid NOT NULL,
    po_id uuid NOT NULL,
    kind character varying(32) NOT NULL,
    invoice_number character varying(64) NOT NULL,
    amount numeric(18,4) NOT NULL,
    currency character varying(3) NOT NULL,
    pdf_storage_key character varying NOT NULL,
    created_at timestamp without time zone NOT NULL,
    updated_at timestamp without time zone NOT NULL,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL,
    CONSTRAINT ck_landing_bills_amount CHECK ((amount > (0)::numeric)),
    CONSTRAINT ck_landing_bills_kind CHECK ((kind IN ('factory', 'freight', 'clearance')))
);

CREATE TABLE public.layby_lines (
    id uuid NOT NULL,
    layby_id uuid NOT NULL,
    sku_id uuid NOT NULL,
    qty integer NOT NULL,
    unit_ex_vat numeric(14,2) NOT NULL,
    created_at timestamp without time zone NOT NULL,
    updated_at timestamp without time zone NOT NULL,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL,
    hold_unit_cost_zar numeric(18,4),
    kit_hold jsonb,
    CONSTRAINT ck_layby_lines_qty CHECK ((qty > 0))
);

CREATE TABLE public.layby_payments (
    id uuid NOT NULL,
    layby_id uuid NOT NULL,
    amount numeric(14,2) NOT NULL,
    tender text NOT NULL,
    paid_on date NOT NULL,
    created_at timestamp without time zone NOT NULL,
    updated_at timestamp without time zone NOT NULL,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL,
    CONSTRAINT ck_layby_payments_amount CHECK ((amount > (0)::numeric)),
    CONSTRAINT ck_layby_payments_tender CHECK ((tender = ANY (ARRAY['cash'::text, 'card'::text])))
);

CREATE TABLE public.laybys (
    id uuid NOT NULL,
    layby_number text NOT NULL,
    customer_id uuid NOT NULL,
    location_id uuid NOT NULL,
    invoice_id uuid,
    due_date date NOT NULL,
    hold_stock boolean NOT NULL,
    status character varying(32) NOT NULL,
    subtotal_ex_vat numeric(14,2) NOT NULL,
    vat_amount numeric(14,2) NOT NULL,
    total_inc_vat numeric(14,2) NOT NULL,
    amount_paid numeric(14,2) NOT NULL,
    notes text,
    created_by_user_id uuid NOT NULL,
    created_at timestamp without time zone NOT NULL,
    updated_at timestamp without time zone NOT NULL,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL,
    vat_rate numeric(5,4) DEFAULT 0.15 NOT NULL,
    CONSTRAINT ck_laybys_status CHECK ((status IN ('open', 'ready', 'completed', 'cancelled')))
);

CREATE TABLE public.location_bins (
    id uuid NOT NULL,
    location_id uuid NOT NULL,
    code character varying(32) NOT NULL,
    row_code character varying(8) NOT NULL,
    bay integer NOT NULL,
    level integer NOT NULL,
    is_default boolean DEFAULT false NOT NULL,
    is_archived boolean DEFAULT false NOT NULL,
    archived_at timestamp without time zone,
    created_at timestamp without time zone NOT NULL,
    updated_at timestamp without time zone NOT NULL,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL,
    CONSTRAINT ck_location_bins_bay CHECK ((bay >= 1)),
    CONSTRAINT ck_location_bins_level CHECK ((level >= 1))
);

CREATE TABLE public.location_stock (
    id uuid NOT NULL,
    sku_id uuid NOT NULL,
    location_id uuid NOT NULL,
    on_hand numeric(14,4) DEFAULT 0 NOT NULL,
    unit_cost_zar numeric(18,4),
    created_at timestamp without time zone NOT NULL,
    updated_at timestamp without time zone NOT NULL,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL,
    CONSTRAINT ck_location_stock_on_hand CHECK ((on_hand >= (0)::numeric))
);

CREATE TABLE public.locations (
    id uuid NOT NULL,
    name character varying(255) NOT NULL,
    type character varying(32) NOT NULL,
    is_archived boolean DEFAULT false NOT NULL,
    archived_at timestamp without time zone,
    created_at timestamp without time zone NOT NULL,
    updated_at timestamp without time zone NOT NULL,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL,
    CONSTRAINT ck_locations_type CHECK ((type IN ('warehouse', 'showroom')))
);

CREATE TABLE public.materials (
    id uuid NOT NULL,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL,
    name character varying(64) NOT NULL,
    family character varying(16) NOT NULL,
    is_archived boolean DEFAULT false NOT NULL,
    archived_at timestamp without time zone,
    created_at timestamp without time zone NOT NULL,
    updated_at timestamp without time zone NOT NULL,
    CONSTRAINT ck_materials_family CHECK ((family IN ('fabric', 'leather', 'wood', 'stone', 'metal', 'glass', 'woven', 'other')))
);

CREATE TABLE public.mcp_action_activity (
    id uuid NOT NULL,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL,
    user_id uuid NOT NULL,
    token_id uuid NOT NULL,
    token_name character varying(80) NOT NULL,
    action character varying(32) NOT NULL,
    action_name character varying(80),
    operation_id uuid,
    source character varying(12) NOT NULL,
    result character varying(12) NOT NULL,
    occurred_at timestamp with time zone NOT NULL
);

CREATE TABLE public.mcp_operations (
    id uuid NOT NULL,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL,
    user_id uuid NOT NULL,
    token_id uuid NOT NULL,
    token_version integer NOT NULL,
    request_id uuid NOT NULL,
    action_name character varying(80) NOT NULL,
    arguments jsonb NOT NULL,
    preview jsonb,
    result jsonb,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    expires_at timestamp with time zone,
    completed_at timestamp with time zone,
    confirmed_by uuid
);

CREATE TABLE public.mcp_token_activity (
    id uuid NOT NULL,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL,
    user_id uuid NOT NULL,
    token_id uuid NOT NULL,
    token_name character varying(80) NOT NULL,
    action character varying(32) NOT NULL,
    source character varying(12) NOT NULL,
    result character varying(12) NOT NULL,
    occurred_at timestamp with time zone NOT NULL
);

CREATE TABLE public.mcp_tokens (
    id uuid NOT NULL,
    user_id uuid NOT NULL,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL,
    name character varying(80) NOT NULL,
    digest character varying(64),
    suffix character varying(4) NOT NULL,
    version integer NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    expires_at timestamp with time zone NOT NULL,
    last_used_at timestamp with time zone,
    revoked_at timestamp with time zone
);

CREATE TABLE public.memberships (
    id uuid NOT NULL,
    user_id uuid NOT NULL,
    team_id uuid NOT NULL,
    role character varying(32) NOT NULL,
    permission_source character varying(32) NOT NULL,
    is_disabled boolean NOT NULL,
    is_legacy_home boolean NOT NULL,
    default_location_id uuid,
    created_at timestamp without time zone NOT NULL,
    updated_at timestamp without time zone NOT NULL
);

CREATE TABLE public.ops_commerce_acknowledgements (
    id uuid NOT NULL,
    created_at timestamp without time zone NOT NULL,
    updated_at timestamp without time zone NOT NULL,
    commitment_id character varying(255) NOT NULL,
    source_sku_id uuid NOT NULL,
    quantity integer NOT NULL,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL,
    CONSTRAINT ck_ops_commerce_acknowledgements_quantity CHECK ((quantity > 0))
);

CREATE TABLE public.ops_commerce_fulfillment_events (
    id uuid NOT NULL,
    created_at timestamp without time zone NOT NULL,
    updated_at timestamp without time zone NOT NULL,
    company_id uuid NOT NULL,
    handoff_id uuid NOT NULL,
    external_order_id character varying(255) NOT NULL,
    revision integer NOT NULL,
    fulfillment_type character varying(16) NOT NULL,
    status character varying(32) NOT NULL,
    fulfillment_promise jsonb,
    occurred_at timestamp without time zone NOT NULL,
    acknowledged_at timestamp without time zone,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL,
    CONSTRAINT ck_ops_commerce_fulfillment_events_revision CHECK ((revision > 0)),
    CONSTRAINT ck_ops_commerce_fulfillment_events_status CHECK ((status IN ('ready_for_delivery', 'out_for_delivery', 'delivered', 'ready_for_collection', 'collected', 'cancelled'))),
    CONSTRAINT ck_ops_commerce_fulfillment_events_type CHECK ((fulfillment_type IN ('delivery', 'collection')))
);

CREATE TABLE public.ops_commerce_orders (
    id uuid NOT NULL,
    created_at timestamp without time zone NOT NULL,
    updated_at timestamp without time zone NOT NULL,
    company_id uuid NOT NULL,
    channel character varying(32) NOT NULL,
    external_order_id character varying(255) NOT NULL,
    external_payment_id character varying(255) NOT NULL,
    gateway_provider character varying(64) NOT NULL,
    gateway_reference character varying(255) NOT NULL,
    currency_code character varying(3) NOT NULL,
    captured_amount_minor integer NOT NULL,
    payload_sha256 character varying(64) NOT NULL,
    payload jsonb NOT NULL,
    correlation_id character varying(255) NOT NULL,
    status character varying(32) NOT NULL,
    failure_code character varying(64),
    attempt_count integer NOT NULL,
    last_attempt_at timestamp without time zone,
    imported_at timestamp without time zone,
    sales_order_id uuid NOT NULL,
    payment_journal_id uuid NOT NULL,
    fulfillment_status character varying(32) DEFAULT 'confirmed'::character varying NOT NULL,
    fulfillment_revision integer DEFAULT 0 NOT NULL,
    cancelled_at timestamp without time zone,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL,
    CONSTRAINT ck_ops_commerce_orders_attempt_count CHECK ((attempt_count >= 0)),
    CONSTRAINT ck_ops_commerce_orders_captured_amount CHECK ((captured_amount_minor > 0)),
    CONSTRAINT ck_ops_commerce_orders_fulfillment_revision CHECK ((fulfillment_revision >= 0)),
    CONSTRAINT ck_ops_commerce_orders_fulfillment_status CHECK ((fulfillment_status IN ('confirmed', 'ready_for_delivery', 'out_for_delivery', 'delivered', 'ready_for_collection', 'collected', 'cancelled'))),
    CONSTRAINT ck_ops_commerce_orders_status CHECK ((status IN ('pending', 'processing', 'stock_conflict', 'imported', 'failed')))
);

CREATE TABLE public.ops_commerce_refund_events (
    id uuid NOT NULL,
    created_at timestamp without time zone NOT NULL,
    updated_at timestamp without time zone NOT NULL,
    company_id uuid NOT NULL,
    handoff_id uuid,
    refund_id uuid,
    provider_refund_id character varying(128) NOT NULL,
    event_key character varying(260) NOT NULL,
    webhook_id character varying(200),
    referenced_capture_id character varying(128) NOT NULL,
    amount_minor integer NOT NULL,
    currency_code character varying(3) NOT NULL,
    result_code character varying(32) NOT NULL,
    outcome character varying(24) NOT NULL,
    canonical_sha256 character varying(64) NOT NULL,
    resolution_code character varying(64),
    provider_event_at timestamp without time zone NOT NULL,
    signature_verified boolean NOT NULL,
    financial_journal_id uuid,
    received_at timestamp without time zone NOT NULL,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL,
    CONSTRAINT ck_ops_commerce_refund_events_amount CHECK ((amount_minor > 0)),
    CONSTRAINT ck_ops_commerce_refund_events_currency CHECK (((currency_code)::text = 'ZAR'::text)),
    CONSTRAINT ck_ops_commerce_refund_events_outcome CHECK ((outcome IN ('succeeded', 'pending', 'failed', 'unknown', 'needs_review')))
);

CREATE TABLE public.ops_commerce_refunds (
    id uuid NOT NULL,
    created_at timestamp without time zone NOT NULL,
    updated_at timestamp without time zone NOT NULL,
    company_id uuid NOT NULL,
    handoff_id uuid NOT NULL,
    sales_order_id uuid NOT NULL,
    requested_by_user_id uuid,
    request_origin character varying(16) NOT NULL,
    idempotency_key character varying(64) NOT NULL,
    amount_minor integer NOT NULL,
    provider_amount_minor integer,
    currency_code character varying(3) NOT NULL,
    allocation jsonb NOT NULL,
    selected_lines jsonb NOT NULL,
    cancel_order boolean NOT NULL,
    status character varying(24) NOT NULL,
    provider_outcome character varying(16),
    provider_refund_id character varying(128),
    provider_result_code character varying(32),
    failure_code character varying(64),
    signature_verified boolean NOT NULL,
    sales_order_balance_adjusted boolean NOT NULL,
    financial_journal_id uuid,
    completed_at timestamp without time zone,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL,
    CONSTRAINT ck_ops_commerce_refunds_amount CHECK ((amount_minor > 0)),
    CONSTRAINT ck_ops_commerce_refunds_currency CHECK (((currency_code)::text = 'ZAR'::text)),
    CONSTRAINT ck_ops_commerce_refunds_origin CHECK ((request_origin IN ('staff', 'provider'))),
    CONSTRAINT ck_ops_commerce_refunds_provider_amount CHECK (((provider_amount_minor IS NULL) OR (provider_amount_minor > 0))),
    CONSTRAINT ck_ops_commerce_refunds_provider_outcome CHECK (((provider_outcome IS NULL) OR (provider_outcome IN ('succeeded', 'pending', 'failed', 'unknown')))),
    CONSTRAINT ck_ops_commerce_refunds_status CHECK ((status IN ('requested', 'dispatching', 'unknown', 'pending', 'succeeded', 'failed', 'needs_review')))
);

CREATE TABLE public.password_reset_tokens (
    id uuid NOT NULL,
    user_id uuid NOT NULL,
    token_hash character varying(64) NOT NULL,
    expires_at timestamp without time zone NOT NULL,
    used_at timestamp without time zone,
    created_at timestamp without time zone NOT NULL
);

CREATE TABLE public.payment_allocations (
    id uuid NOT NULL,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL,
    payment_id uuid NOT NULL,
    invoice_id uuid,
    bill_id uuid,
    amount numeric(14,2) NOT NULL,
    amount_zar numeric(14,2) NOT NULL,
    cleared_zar numeric(14,2) NOT NULL,
    applied_on date,
    reversed_at timestamp with time zone,
    CONSTRAINT ck_payment_allocations_amount CHECK (((amount > (0)::numeric) AND (amount_zar >= (0)::numeric) AND (cleared_zar > (0)::numeric))),
    CONSTRAINT ck_payment_allocations_document CHECK (((invoice_id IS NULL) <> (bill_id IS NULL)))
);

CREATE TABLE public.payment_reminder_sends (
    id uuid NOT NULL,
    created_at timestamp without time zone NOT NULL,
    updated_at timestamp without time zone NOT NULL,
    invoice_id uuid NOT NULL,
    offset_days integer NOT NULL,
    status character varying(16) NOT NULL,
    sent_at timestamp without time zone,
    comms_message_id uuid,
    amount_owing numeric(14,2) DEFAULT '0'::numeric NOT NULL,
    error text,
    actor_user_id uuid,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL
);

CREATE TABLE public.payment_terms (
    id uuid NOT NULL,
    created_at timestamp without time zone NOT NULL,
    updated_at timestamp without time zone NOT NULL,
    name character varying(255) NOT NULL,
    days integer DEFAULT 0 NOT NULL,
    method character varying(32) DEFAULT ''::character varying NOT NULL,
    due_next_month boolean DEFAULT false NOT NULL,
    is_active boolean DEFAULT true NOT NULL,
    is_default boolean DEFAULT false NOT NULL,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL
);

CREATE TABLE public.payments (
    id uuid NOT NULL,
    payment_number character varying(32) NOT NULL,
    direction character varying(8) NOT NULL,
    invoice_id uuid,
    bill_id uuid,
    amount numeric(14,2) NOT NULL,
    currency character varying(8) NOT NULL,
    fx_to_zar numeric(14,6) DEFAULT 1 NOT NULL,
    amount_zar numeric(14,2) NOT NULL,
    fx_gain_loss_zar numeric(14,2) DEFAULT 0 NOT NULL,
    paid_on date NOT NULL,
    created_at timestamp without time zone NOT NULL,
    updated_at timestamp without time zone NOT NULL,
    is_reconciled boolean DEFAULT false NOT NULL,
    reconciled_at timestamp without time zone,
    tender character varying(8),
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL,
    reference text,
    voided_at timestamp with time zone,
    voided_by_id uuid,
    void_reason text,
    bank_account_code character varying(16),
    customer_id uuid,
    supplier_id uuid,
    CONSTRAINT ck_payments_direction CHECK ((direction IN ('in', 'out'))),
    CONSTRAINT ck_payments_direction_target CHECK (((((direction)::text = 'in'::text) AND (bill_id IS NULL) AND (supplier_id IS NULL) AND ((invoice_id IS NULL) <> (customer_id IS NULL))) OR (((direction)::text = 'out'::text) AND (invoice_id IS NULL) AND (customer_id IS NULL) AND ((bill_id IS NULL) <> (supplier_id IS NULL))))),
    CONSTRAINT ck_payments_tender CHECK (((tender IS NULL) OR (tender IN ('cash', 'card', 'deposit', 'eft'))))
);

CREATE TABLE public.pick_allocations (
    id uuid NOT NULL,
    pick_line_id uuid NOT NULL,
    location_id uuid NOT NULL,
    qty integer NOT NULL,
    created_at timestamp without time zone NOT NULL,
    updated_at timestamp without time zone NOT NULL,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL,
    CONSTRAINT ck_pick_allocations_qty CHECK ((qty > 0))
);

CREATE TABLE public.pick_lines (
    id uuid NOT NULL,
    pick_id uuid NOT NULL,
    sku_id uuid NOT NULL,
    qty_needed integer NOT NULL,
    created_at timestamp without time zone NOT NULL,
    updated_at timestamp without time zone NOT NULL,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL,
    CONSTRAINT ck_pick_lines_qty_needed CHECK ((qty_needed > 0))
);

CREATE TABLE public.picks (
    id uuid NOT NULL,
    number text NOT NULL,
    source_type character varying(32) NOT NULL,
    source_id uuid,
    kit_sku_id uuid,
    kit_qty integer,
    status character varying(32) NOT NULL,
    staging_location_id uuid,
    customer_id uuid,
    invoice_id uuid,
    created_at timestamp without time zone NOT NULL,
    updated_at timestamp without time zone NOT NULL,
    sales_order_line_id uuid,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL,
    CONSTRAINT ck_picks_kit_header CHECK ((((kit_sku_id IS NULL) AND (kit_qty IS NULL)) OR ((kit_sku_id IS NOT NULL) AND (kit_qty IS NOT NULL) AND (kit_qty > 0)))),
    CONSTRAINT ck_picks_source_type CHECK ((source_type IN ('invoice', 'layby', 'till', 'sales_order'))),
    CONSTRAINT ck_picks_status CHECK ((status IN ('draft', 'confirmed', 'picking', 'staged', 'cancelled')))
);

CREATE TABLE public.po_lines (
    id uuid NOT NULL,
    po_id uuid NOT NULL,
    sku_id uuid,
    qty numeric(14,4) NOT NULL,
    factory_unit_amount numeric(18,4),
    unit_cost_zar numeric(18,4),
    created_at timestamp without time zone NOT NULL,
    updated_at timestamp without time zone NOT NULL,
    supplier_code character varying(128),
    description character varying(512),
    notes text,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL,
    CONSTRAINT ck_po_lines_factory_unit_amount CHECK ((factory_unit_amount > (0)::numeric)),
    CONSTRAINT ck_po_lines_qty CHECK ((qty >= (1)::numeric))
);

CREATE TABLE public.portal_access (
    id uuid NOT NULL,
    created_at timestamp without time zone DEFAULT now() NOT NULL,
    updated_at timestamp without time zone DEFAULT now() NOT NULL,
    clerk_user_id character varying(255) NOT NULL,
    organisation_id uuid NOT NULL,
    portal_user_id uuid NOT NULL,
    customer_id uuid NOT NULL,
    customer_name character varying(255) NOT NULL,
    email character varying(320) NOT NULL,
    revoked_at timestamp without time zone
);

CREATE TABLE public.portal_invitations (
    id uuid NOT NULL,
    created_at timestamp without time zone DEFAULT now() NOT NULL,
    updated_at timestamp without time zone DEFAULT now() NOT NULL,
    organisation_id uuid NOT NULL,
    customer_id uuid NOT NULL,
    email character varying(320) NOT NULL,
    token_hash character varying(64) NOT NULL,
    expires_at timestamp without time zone NOT NULL,
    invited_by_user_id uuid NOT NULL,
    used_at timestamp without time zone,
    accepted_by_clerk_user_id character varying(255),
    revoked_at timestamp without time zone
);

CREATE TABLE public.price_list_items (
    id uuid NOT NULL,
    price_list_id uuid NOT NULL,
    sku_id uuid NOT NULL,
    unit_ex_vat numeric(12,2) NOT NULL,
    created_at timestamp without time zone NOT NULL,
    updated_at timestamp without time zone NOT NULL,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL,
    CONSTRAINT ck_price_list_items_unit_ex_vat_positive CHECK ((unit_ex_vat > (0)::numeric))
);

CREATE TABLE public.price_lists (
    id uuid NOT NULL,
    name text NOT NULL,
    created_at timestamp without time zone NOT NULL,
    updated_at timestamp without time zone NOT NULL,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL,
    is_archived boolean DEFAULT false NOT NULL,
    till_require_listed_price boolean DEFAULT false NOT NULL
);

CREATE TABLE public.product_group_variants (
    id uuid NOT NULL,
    created_at timestamp without time zone NOT NULL,
    updated_at timestamp without time zone NOT NULL,
    product_group_id uuid NOT NULL,
    source_sku_id uuid NOT NULL,
    options jsonb NOT NULL,
    option_signature character varying(2048) NOT NULL,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL
);

CREATE TABLE public.product_groups (
    id uuid NOT NULL,
    created_at timestamp without time zone NOT NULL,
    updated_at timestamp without time zone NOT NULL,
    title character varying(255) NOT NULL,
    options jsonb NOT NULL,
    storefront_published boolean DEFAULT false NOT NULL,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL
);

CREATE TABLE public.proformas (
    id uuid NOT NULL,
    supplier_id uuid NOT NULL,
    invoice_number character varying(64) NOT NULL,
    invoice_date date NOT NULL,
    currency character varying(3) NOT NULL,
    pdf_storage_key character varying NOT NULL,
    created_at timestamp without time zone NOT NULL,
    updated_at timestamp without time zone NOT NULL,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL,
    is_archived boolean DEFAULT false NOT NULL
);

CREATE TABLE public.purchase_orders (
    id uuid NOT NULL,
    po_number character varying(32) NOT NULL,
    supplier_id uuid NOT NULL,
    proforma_id uuid,
    status character varying(32) DEFAULT 'open'::character varying NOT NULL,
    fx_to_zar numeric(18,6),
    received_location_id uuid,
    created_at timestamp without time zone NOT NULL,
    updated_at timestamp without time zone NOT NULL,
    ordered_at timestamp with time zone,
    on_water_at timestamp with time zone,
    landed_at timestamp with time zone,
    received_at timestamp with time zone,
    is_archive boolean DEFAULT false NOT NULL,
    intake_snapshot jsonb,
    supplier_ref character varying(128),
    notes text,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL,
    cin7_source_payload jsonb,
    CONSTRAINT ck_purchase_orders_status CHECK ((status IN ('pending_approval', 'rejected', 'open', 'on_water', 'landed', 'received')))
);

CREATE TABLE public.quote_lines (
    id uuid NOT NULL,
    created_at timestamp without time zone NOT NULL,
    updated_at timestamp without time zone NOT NULL,
    quote_id uuid NOT NULL,
    sku_id uuid NOT NULL,
    qty integer NOT NULL,
    unit_ex_vat numeric(14,2) NOT NULL,
    description text NOT NULL,
    notes text,
    discount_percent numeric(5,2) DEFAULT '0'::numeric NOT NULL,
    price_warning text,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL,
    CONSTRAINT ck_quote_lines_discount_percent CHECK (((discount_percent >= (0)::numeric) AND (discount_percent <= (100)::numeric))),
    CONSTRAINT ck_quote_lines_qty CHECK ((qty > 0))
);

CREATE TABLE public.quotes (
    id uuid NOT NULL,
    created_at timestamp without time zone NOT NULL,
    updated_at timestamp without time zone NOT NULL,
    quote_number text NOT NULL,
    customer_id uuid NOT NULL,
    status character varying(32) NOT NULL,
    subtotal_ex_vat numeric(14,2) NOT NULL,
    vat_amount numeric(14,2) NOT NULL,
    total_inc_vat numeric(14,2) NOT NULL,
    notes text,
    created_by_user_id uuid NOT NULL,
    prices_include_vat boolean DEFAULT true NOT NULL,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL,
    sales_staff_id uuid,
    valid_until date,
    internal_note text,
    converted_invoice_id uuid,
    vat_rate numeric(5,4) DEFAULT 0.15 NOT NULL,
    CONSTRAINT ck_quotes_status CHECK ((status IN ('draft', 'sent', 'accepted', 'expired', 'cancelled', 'converted')))
);

CREATE TABLE public.record_workspace_batches (
    id uuid NOT NULL,
    created_at timestamp without time zone DEFAULT now() NOT NULL,
    updated_at timestamp without time zone DEFAULT now() NOT NULL,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL,
    actor_user_id uuid NOT NULL,
    request_id uuid NOT NULL,
    resource character varying(64) NOT NULL,
    action character varying(32) NOT NULL,
    payload_hash character varying(64) NOT NULL,
    selection jsonb DEFAULT '[]'::jsonb NOT NULL,
    result jsonb NOT NULL
);

CREATE TABLE public.release_migration_receipts (
    source_commit character varying(40) NOT NULL,
    schema_revision character varying(64) NOT NULL,
    policy_sha256 character varying(64) NOT NULL,
    from_revision character varying(64),
    completed_at timestamp without time zone DEFAULT now() NOT NULL
);

CREATE TABLE public.repeating_invoice_lines (
    id uuid NOT NULL,
    schedule_id uuid NOT NULL,
    description character varying(512) NOT NULL,
    qty integer NOT NULL,
    unit_ex_vat numeric(14,2) NOT NULL,
    sort_order integer DEFAULT 0 NOT NULL,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL,
    CONSTRAINT ck_repeating_invoice_lines_qty CHECK ((qty > 0))
);

CREATE TABLE public.repeating_invoices (
    id uuid NOT NULL,
    customer_id uuid NOT NULL,
    name character varying(255),
    day_of_month integer NOT NULL,
    next_date date NOT NULL,
    is_active boolean DEFAULT true NOT NULL,
    created_by uuid,
    created_at timestamp without time zone NOT NULL,
    updated_at timestamp without time zone NOT NULL,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL,
    end_date date,
    has_issued boolean,
    CONSTRAINT ck_repeating_invoices_day_of_month CHECK (((day_of_month >= 1) AND (day_of_month <= 28)))
);

CREATE TABLE public.role_permissions (
    role_id uuid NOT NULL,
    key character varying(64) NOT NULL,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL
);

CREATE TABLE public.roles (
    id uuid NOT NULL,
    slug character varying(32) NOT NULL,
    name character varying(255) NOT NULL,
    is_system boolean DEFAULT false NOT NULL,
    is_owner_preset boolean DEFAULT false NOT NULL,
    created_at timestamp without time zone NOT NULL,
    updated_at timestamp without time zone NOT NULL,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL
);

CREATE TABLE public.sales_order_lines (
    id uuid NOT NULL,
    created_at timestamp without time zone NOT NULL,
    updated_at timestamp without time zone NOT NULL,
    sales_order_id uuid NOT NULL,
    sku_id uuid NOT NULL,
    qty integer NOT NULL,
    unit_ex_vat numeric(14,2) NOT NULL,
    description text NOT NULL,
    notes text,
    held_qty integer NOT NULL,
    hold_location_id uuid,
    hold_unit_cost_zar numeric(18,4),
    fulfillment_promise jsonb,
    price_warning text,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL,
    discount_percent numeric(5,2),
    kit_hold jsonb,
    CONSTRAINT ck_sales_order_lines_held_qty CHECK ((held_qty >= 0)),
    CONSTRAINT ck_sales_order_lines_qty CHECK ((qty > 0))
);

CREATE TABLE public.sales_order_payments (
    id uuid NOT NULL,
    created_at timestamp without time zone NOT NULL,
    updated_at timestamp without time zone NOT NULL,
    sales_order_id uuid NOT NULL,
    amount numeric(14,2) NOT NULL,
    tender text NOT NULL,
    paid_on date NOT NULL,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL,
    CONSTRAINT ck_sales_order_payments_amount CHECK ((amount > (0)::numeric)),
    CONSTRAINT ck_sales_order_payments_tender CHECK ((tender = ANY (ARRAY['cash'::text, 'eft'::text])))
);

CREATE TABLE public.sales_orders (
    id uuid NOT NULL,
    created_at timestamp without time zone NOT NULL,
    updated_at timestamp without time zone NOT NULL,
    so_number text NOT NULL,
    customer_id uuid NOT NULL,
    quote_id uuid,
    location_id uuid,
    invoice_id uuid,
    hold_stock boolean NOT NULL,
    awaiting_stock boolean NOT NULL,
    status character varying(32) NOT NULL,
    subtotal_ex_vat numeric(14,2) NOT NULL,
    vat_amount numeric(14,2) NOT NULL,
    total_inc_vat numeric(14,2) NOT NULL,
    amount_paid numeric(14,2) NOT NULL,
    notes text,
    created_by_user_id uuid,
    fulfillment_promise jsonb,
    is_archive boolean DEFAULT false NOT NULL,
    prices_include_vat boolean DEFAULT true NOT NULL,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL,
    cin7_source_payload jsonb,
    vat_rate numeric(5,4) DEFAULT 0.15 NOT NULL,
    CONSTRAINT ck_sales_orders_status CHECK ((status IN ('draft', 'open', 'awaiting_stock', 'invoiced', 'cancelled')))
);

CREATE TABLE public.sales_staff (
    id uuid NOT NULL,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL,
    name character varying(120) NOT NULL,
    short_name character varying(32),
    commission_rate numeric(5,2) DEFAULT 0 NOT NULL,
    is_active boolean DEFAULT true NOT NULL,
    created_at timestamp without time zone NOT NULL,
    updated_at timestamp without time zone NOT NULL,
    CONSTRAINT ck_sales_staff_rate CHECK (((commission_rate >= (0)::numeric) AND (commission_rate <= (100)::numeric)))
);

CREATE TABLE public.sku_bom_lines (
    id uuid NOT NULL,
    parent_sku_id uuid NOT NULL,
    component_sku_id uuid NOT NULL,
    qty numeric(14,4) NOT NULL,
    created_at timestamp without time zone NOT NULL,
    updated_at timestamp without time zone NOT NULL,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL,
    CONSTRAINT ck_sku_bom_lines_no_self_parent CHECK ((parent_sku_id <> component_sku_id)),
    CONSTRAINT ck_sku_bom_lines_qty CHECK ((qty > (0)::numeric))
);

CREATE TABLE public.sku_categories (
    id uuid NOT NULL,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL,
    name character varying(64) NOT NULL,
    parent_id uuid,
    shop_category character varying(64),
    is_archived boolean DEFAULT false NOT NULL,
    archived_at timestamp without time zone,
    created_at timestamp without time zone NOT NULL,
    updated_at timestamp without time zone NOT NULL,
    CONSTRAINT ck_sku_categories_not_own_parent CHECK ((parent_id <> id)),
    CONSTRAINT ck_sku_categories_shop_top_level CHECK (((shop_category IS NULL) OR (parent_id IS NULL)))
);

CREATE TABLE public.sku_materials (
    id uuid NOT NULL,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL,
    sku_id uuid NOT NULL,
    material_id uuid NOT NULL,
    "position" smallint NOT NULL,
    created_at timestamp without time zone NOT NULL,
    updated_at timestamp without time zone NOT NULL,
    CONSTRAINT ck_sku_materials_position CHECK (("position" >= 0))
);

CREATE TABLE public.sku_stock (
    id uuid NOT NULL,
    sku_id uuid NOT NULL,
    on_order numeric(14,4) DEFAULT 0 NOT NULL,
    created_at timestamp without time zone NOT NULL,
    updated_at timestamp without time zone NOT NULL,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL,
    CONSTRAINT ck_sku_stock_on_order CHECK ((on_order >= (0)::numeric))
);

CREATE TABLE public.sku_supplier_prices (
    id uuid NOT NULL,
    created_at timestamp without time zone NOT NULL,
    updated_at timestamp without time zone NOT NULL,
    sku_id uuid NOT NULL,
    supplier_id uuid NOT NULL,
    supplier_sku character varying(128),
    latest_price numeric(18,4),
    fixed_price numeric(18,4),
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL,
    min_order_qty integer,
    pack_multiple integer,
    CONSTRAINT ck_sku_supplier_prices_min_order_qty CHECK ((min_order_qty >= 1)),
    CONSTRAINT ck_sku_supplier_prices_pack_multiple CHECK ((pack_multiple >= 1))
);

CREATE TABLE public.skus (
    id uuid NOT NULL,
    our_ref character varying(64) NOT NULL,
    our_barcode character varying(64) NOT NULL,
    name character varying(255) NOT NULL,
    design character varying(255) NOT NULL,
    fabric character varying(255) NOT NULL,
    supplier_ref character varying(128),
    photo_storage_key character varying,
    created_at timestamp without time zone NOT NULL,
    updated_at timestamp without time zone NOT NULL,
    wholesale_ex_vat numeric(12,2),
    retail_ex_vat numeric(14,4),
    category character varying(64),
    preferred_supplier_id uuid,
    lead_time_days integer,
    reorder_min integer,
    carton_count integer DEFAULT 1 NOT NULL,
    storefront_published boolean DEFAULT false NOT NULL,
    made_to_order_capacity integer,
    made_to_order_lead_time_min_days integer,
    made_to_order_lead_time_max_days integer,
    made_to_order_expires_at timestamp with time zone,
    made_to_order_offer_id uuid,
    stockist_ex_vat numeric(12,2),
    decorator_ex_vat numeric(12,2),
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL,
    is_sellable boolean DEFAULT true NOT NULL,
    is_archived boolean DEFAULT false NOT NULL,
    archived_at timestamp without time zone,
    archived_by_id uuid,
    till_no_stock_required boolean DEFAULT false NOT NULL,
    exclude_from_commission boolean DEFAULT false NOT NULL,
    storefront_hidden boolean DEFAULT false NOT NULL,
    width_cm numeric(8,2),
    depth_cm numeric(8,2),
    height_cm numeric(8,2),
    diameter_cm numeric(8,2),
    notes text,
    piece_count integer,
    gallery_photo_keys text[],
    storefront_catalogue_selected boolean DEFAULT false NOT NULL,
    setting_photo_storage_key character varying,
    detail_photo_storage_key character varying,
    swatch_hex character varying(7),
    second_detail_photo_storage_key character varying,
    category_id uuid,
    subcategory_id uuid,
    colour_name character varying(64),
    main_material_id uuid,
    sell_multiple integer DEFAULT 1 NOT NULL,
    min_sell_qty integer DEFAULT 1 NOT NULL,
    order_up_to integer,
    do_not_reorder boolean DEFAULT false NOT NULL,
    CONSTRAINT ck_skus_carton_count CHECK ((carton_count >= 1)),
    CONSTRAINT ck_skus_made_to_order_offer_complete CHECK ((((made_to_order_capacity IS NULL) AND (made_to_order_lead_time_min_days IS NULL) AND (made_to_order_lead_time_max_days IS NULL) AND (made_to_order_expires_at IS NULL) AND (made_to_order_offer_id IS NULL)) OR ((made_to_order_capacity >= 0) AND (made_to_order_lead_time_min_days >= 1) AND (made_to_order_lead_time_max_days >= made_to_order_lead_time_min_days) AND (made_to_order_expires_at IS NOT NULL) AND (made_to_order_offer_id IS NOT NULL)))),
    CONSTRAINT ck_skus_min_sell_qty CHECK (((min_sell_qty >= 1) AND
CASE
    WHEN (sell_multiple >= 1) THEN ((min_sell_qty % sell_multiple) = 0)
    ELSE false
END)),
    CONSTRAINT ck_skus_order_up_to CHECK ((order_up_to >= 1)),
    CONSTRAINT ck_skus_positive_dimensions CHECK (((width_cm > (0)::numeric) AND (depth_cm > (0)::numeric) AND (height_cm > (0)::numeric) AND (diameter_cm > (0)::numeric))),
    CONSTRAINT ck_skus_positive_piece_count CHECK ((piece_count >= 1)),
    CONSTRAINT ck_skus_sell_multiple CHECK ((sell_multiple >= 1)),
    CONSTRAINT ck_skus_subcategory_needs_category CHECK (((subcategory_id IS NULL) OR (category_id IS NOT NULL))),
    CONSTRAINT ck_skus_swatch_hex CHECK (((swatch_hex IS NULL) OR ((swatch_hex)::text ~ '^#[0-9a-f]{6}$'::text))),
    CONSTRAINT ck_skus_three_gallery_photos CHECK (((cardinality(gallery_photo_keys) = 3) AND (array_position(gallery_photo_keys, NULL::text) IS NULL)))
);

CREATE TABLE public.stock_adjustment_lines (
    id uuid NOT NULL,
    adjustment_id uuid NOT NULL,
    sku_id uuid NOT NULL,
    qty_delta numeric(14,4) NOT NULL,
    unit_cost_zar numeric(18,4),
    created_at timestamp without time zone NOT NULL,
    updated_at timestamp without time zone NOT NULL,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL,
    CONSTRAINT ck_stock_adjustment_lines_qty_delta CHECK ((qty_delta <> (0)::numeric))
);

CREATE TABLE public.stock_adjustments (
    id uuid NOT NULL,
    location_id uuid NOT NULL,
    reason character varying(32) NOT NULL,
    notes text,
    status character varying(32) NOT NULL,
    created_by_user_id uuid NOT NULL,
    created_at timestamp without time zone NOT NULL,
    updated_at timestamp without time zone NOT NULL,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL,
    CONSTRAINT ck_stock_adjustments_reason CHECK ((reason IN ('opening', 'damage', 'theft', 'count_fix', 'write_off'))),
    CONSTRAINT ck_stock_adjustments_status CHECK ((status IN ('draft', 'completed', 'cancelled')))
);

CREATE TABLE public.stock_reservation_changes (
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL,
    sku_id uuid NOT NULL,
    changed_at timestamp with time zone NOT NULL
);

CREATE TABLE public.stock_reservations (
    id uuid NOT NULL,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL,
    sku_id uuid NOT NULL,
    qty integer NOT NULL,
    holder_kind character varying(16) NOT NULL,
    holder_id uuid NOT NULL,
    location_id uuid NOT NULL,
    expires_at timestamp with time zone,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT ck_stock_reservations_holder_kind CHECK ((holder_kind IN ('basket', 'held_sale', 'invoice'))),
    CONSTRAINT ck_stock_reservations_qty CHECK ((qty > 0))
);

CREATE TABLE public.stock_return_lines (
    id uuid NOT NULL,
    return_id uuid NOT NULL,
    invoice_line_id uuid NOT NULL,
    sku_id uuid,
    qty integer NOT NULL,
    created_at timestamp without time zone NOT NULL,
    updated_at timestamp without time zone NOT NULL,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL,
    CONSTRAINT ck_stock_return_lines_qty CHECK ((qty > 0))
);

CREATE TABLE public.stock_returns (
    id uuid NOT NULL,
    return_number text NOT NULL,
    invoice_id uuid NOT NULL,
    location_id uuid NOT NULL,
    credit_note_id uuid,
    reason character varying(32) NOT NULL,
    disposition character varying(32) NOT NULL,
    status character varying(32) NOT NULL,
    notes text,
    created_by_user_id uuid NOT NULL,
    created_at timestamp without time zone NOT NULL,
    updated_at timestamp without time zone NOT NULL,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL,
    CONSTRAINT ck_stock_returns_disposition CHECK ((disposition IN ('restock', 'write_off'))),
    CONSTRAINT ck_stock_returns_reason CHECK ((reason IN ('damaged', 'unwanted', 'wrong_item', 'other'))),
    CONSTRAINT ck_stock_returns_status CHECK ((status IN ('draft', 'completed', 'cancelled')))
);

CREATE TABLE public.stocktake_lines (
    id uuid NOT NULL,
    stocktake_id uuid NOT NULL,
    sku_id uuid NOT NULL,
    expected_qty numeric(14,4) NOT NULL,
    counted_qty numeric(14,4),
    created_at timestamp without time zone NOT NULL,
    updated_at timestamp without time zone NOT NULL,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL
);

CREATE TABLE public.stocktakes (
    id uuid NOT NULL,
    location_id uuid NOT NULL,
    status character varying(32) NOT NULL,
    started_at timestamp without time zone NOT NULL,
    completed_at timestamp without time zone,
    created_by_user_id uuid NOT NULL,
    created_at timestamp without time zone NOT NULL,
    updated_at timestamp without time zone NOT NULL,
    category character varying(64),
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL,
    CONSTRAINT ck_stocktakes_status CHECK ((status IN ('in_progress', 'completed', 'cancelled')))
);

CREATE TABLE public.storefront_stock_request_reports (
    id uuid NOT NULL,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL,
    received_at timestamp with time zone NOT NULL,
    items jsonb NOT NULL
);

CREATE TABLE public.supplier_addresses (
    id uuid NOT NULL,
    created_at timestamp without time zone NOT NULL,
    updated_at timestamp without time zone NOT NULL,
    supplier_id uuid NOT NULL,
    natural_key character varying(64) NOT NULL,
    address_type character varying(32),
    is_default boolean DEFAULT false NOT NULL,
    line1 text,
    line2 text,
    city character varying(128),
    state character varying(128),
    postcode character varying(32),
    country character varying(128),
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL
);

CREATE TABLE public.supplier_contacts (
    id uuid NOT NULL,
    created_at timestamp without time zone NOT NULL,
    updated_at timestamp without time zone NOT NULL,
    supplier_id uuid NOT NULL,
    natural_key character varying(64) NOT NULL,
    name character varying(255),
    job_title character varying(255),
    phone character varying(64),
    mobile character varying(64),
    fax character varying(64),
    email character varying(255),
    website character varying(255),
    comment text,
    is_default boolean DEFAULT false NOT NULL,
    include_in_emails boolean DEFAULT false NOT NULL,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL
);

CREATE TABLE public.suppliers (
    id uuid NOT NULL,
    name character varying(255) NOT NULL,
    default_currency character varying(3) DEFAULT 'USD'::character varying NOT NULL,
    created_at timestamp without time zone NOT NULL,
    updated_at timestamp without time zone NOT NULL,
    vat_number character varying(64),
    address text,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL,
    is_archived boolean DEFAULT false NOT NULL
);

CREATE TABLE public.tax_invoices (
    id uuid NOT NULL,
    invoice_number character varying(32) NOT NULL,
    customer_id uuid NOT NULL,
    issue_date date NOT NULL,
    subtotal_ex_vat numeric(14,2) NOT NULL,
    vat_amount numeric(16,4) NOT NULL,
    total_inc_vat numeric(16,4) NOT NULL,
    amount_paid numeric(14,2) DEFAULT 0 NOT NULL,
    created_at timestamp without time zone NOT NULL,
    updated_at timestamp without time zone NOT NULL,
    due_date date,
    is_archive boolean DEFAULT false NOT NULL,
    payment_status character varying(32) DEFAULT 'unpaid'::character varying NOT NULL,
    reminders_paused boolean DEFAULT false NOT NULL,
    prices_include_vat boolean DEFAULT true NOT NULL,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL,
    cin7_source_payload jsonb,
    on_account boolean DEFAULT false NOT NULL,
    note_printed text,
    note_internal text,
    sales_staff_id uuid,
    archived_at timestamp with time zone,
    archived_by_id uuid,
    source character varying(16) DEFAULT 'manual'::character varying NOT NULL,
    vat_rate numeric(5,4) DEFAULT 0.15 NOT NULL,
    amount_credited numeric(14,2) DEFAULT 0 NOT NULL
);

CREATE TABLE public.tax_rules (
    id uuid NOT NULL,
    created_at timestamp without time zone NOT NULL,
    updated_at timestamp without time zone NOT NULL,
    name character varying(255) NOT NULL,
    tax_code character varying(64) DEFAULT ''::character varying NOT NULL,
    account_code character varying(32) DEFAULT ''::character varying NOT NULL,
    inclusive boolean DEFAULT false NOT NULL,
    is_active boolean DEFAULT true NOT NULL,
    percent numeric(8,2) DEFAULT '0'::numeric NOT NULL,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL
);

CREATE TABLE public.team_settings (
    id uuid NOT NULL,
    team_id uuid NOT NULL,
    vat_rate numeric(5,4) NOT NULL,
    home_currency character varying(3) NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL,
    always_prefer_warehouse boolean DEFAULT true NOT NULL,
    pick_priority jsonb DEFAULT '[]'::jsonb NOT NULL,
    legal_name text DEFAULT 'Firstout'::text NOT NULL,
    trading_name text,
    address text DEFAULT 'Kramerville, Johannesburg, South Africa'::text NOT NULL,
    vat_number text DEFAULT '4123456789'::text NOT NULL,
    cipc_number text,
    bank_name text,
    bank_account text,
    bank_branch_code text,
    payment_terms_days integer DEFAULT 30 NOT NULL,
    default_receive_location_id uuid,
    default_till_location_id uuid,
    logo_storage_key text,
    max_till_discount_percent numeric(5,2),
    po_approval_threshold_zar numeric(14,2),
    session_ttl_hours integer DEFAULT 12 NOT NULL,
    smtp_host character varying(255),
    smtp_port integer,
    smtp_security character varying(16) DEFAULT 'starttls'::character varying NOT NULL,
    smtp_username character varying(255),
    smtp_password_encrypted bytea,
    smtp_from_address character varying(255),
    smtp_from_name character varying(255),
    smtp_reply_to character varying(255),
    wa_phone_number_id character varying(64),
    wa_business_account_id character varying(64),
    wa_access_token_encrypted bytea,
    wa_app_secret_encrypted bytea,
    wa_invoice_template_name character varying(128),
    wa_template_lang character varying(16) DEFAULT 'en'::character varying NOT NULL,
    payment_reminders_enabled boolean DEFAULT false NOT NULL,
    payment_reminder_steps jsonb,
    payment_reminders_last_run_on date,
    auto_process_exact_supplier_invoices boolean DEFAULT false NOT NULL,
    label_width_mm integer DEFAULT 100 NOT NULL,
    label_height_mm integer DEFAULT 60 NOT NULL,
    label_show_name boolean DEFAULT true NOT NULL,
    label_show_reference boolean DEFAULT true NOT NULL,
    label_show_barcode boolean DEFAULT true NOT NULL,
    label_show_logo boolean DEFAULT false NOT NULL,
    till_hold_hours integer DEFAULT 3 NOT NULL,
    document_template jsonb,
    financial_year_start_month integer DEFAULT 3 NOT NULL,
    CONSTRAINT ck_team_settings_session_ttl_hours CHECK (((session_ttl_hours >= 1) AND (session_ttl_hours <= 720))),
    CONSTRAINT ck_team_settings_smtp_port CHECK (((smtp_port IS NULL) OR ((smtp_port >= 1) AND (smtp_port <= 65535)))),
    CONSTRAINT ck_team_settings_smtp_security CHECK ((smtp_security IN ('starttls', 'ssl', 'plain'))),
    CONSTRAINT ck_team_settings_till_hold_hours CHECK (((till_hold_hours >= 1) AND (till_hold_hours <= 24))),
    CONSTRAINT ck_team_settings_year_month CHECK (((financial_year_start_month >= 1) AND (financial_year_start_month <= 12)))
);

CREATE TABLE public.teams (
    id uuid NOT NULL,
    name character varying(255) NOT NULL,
    created_at timestamp without time zone NOT NULL,
    updated_at timestamp without time zone NOT NULL,
    slug character varying(63) NOT NULL,
    status character varying(24) DEFAULT 'active'::character varying NOT NULL,
    clerk_org_id character varying(255),
    storefront_curated_catalogue boolean DEFAULT false NOT NULL
);

CREATE TABLE public.tenant_invitations (
    id uuid NOT NULL,
    created_at timestamp without time zone DEFAULT now() NOT NULL,
    updated_at timestamp without time zone DEFAULT now() NOT NULL,
    team_id uuid NOT NULL,
    email character varying(320) NOT NULL,
    role character varying(32) NOT NULL,
    clerk_invitation_id character varying(255),
    status character varying(24) NOT NULL,
    invited_by_user_id uuid NOT NULL,
    approved_keys character varying(64)[],
    reissued_from_id uuid
);

CREATE TABLE public.tenant_provisioning_attempts (
    id uuid NOT NULL,
    created_at timestamp without time zone DEFAULT now() NOT NULL,
    updated_at timestamp without time zone DEFAULT now() NOT NULL,
    clerk_user_id character varying(255) NOT NULL,
    slug character varying(63) NOT NULL,
    payload_digest character varying(64) NOT NULL,
    clerk_org_id character varying(255),
    result_team_id uuid
);

CREATE TABLE public.till_baskets (
    id uuid NOT NULL,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL,
    location_id uuid NOT NULL,
    user_id uuid NOT NULL,
    customer_id uuid,
    note character varying(500),
    pick_id uuid,
    linked_pick_ids jsonb NOT NULL,
    lines jsonb NOT NULL,
    version integer DEFAULT 1 NOT NULL,
    last_operation_id uuid,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL,
    expires_at timestamp with time zone,
    expired_at timestamp with time zone,
    note_printed text,
    note_internal text,
    sales_staff_id uuid,
    quote_id uuid,
    CONSTRAINT ck_till_baskets_version CHECK ((version >= 1))
);

CREATE TABLE public.transfer_lines (
    id uuid NOT NULL,
    transfer_id uuid NOT NULL,
    sku_id uuid NOT NULL,
    qty_dispatched numeric(14,4) NOT NULL,
    qty_received numeric(14,4),
    from_bin_id uuid,
    to_bin_id uuid,
    unit_cost_zar numeric(18,4),
    created_at timestamp without time zone NOT NULL,
    updated_at timestamp without time zone NOT NULL,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL,
    CONSTRAINT ck_transfer_lines_qty_dispatched CHECK ((qty_dispatched > (0)::numeric)),
    CONSTRAINT ck_transfer_lines_qty_received CHECK (((qty_received IS NULL) OR (qty_received >= (0)::numeric)))
);

CREATE TABLE public.transfers (
    id uuid NOT NULL,
    transfer_number text NOT NULL,
    status character varying(32) NOT NULL,
    from_location_id uuid NOT NULL,
    to_location_id uuid NOT NULL,
    created_by_user_id uuid NOT NULL,
    dispatched_at timestamp without time zone,
    dispatched_by_user_id uuid,
    received_at timestamp without time zone,
    received_by_user_id uuid,
    received_display_name text,
    notes text,
    created_at timestamp without time zone NOT NULL,
    updated_at timestamp without time zone NOT NULL,
    pick_id uuid,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL,
    CONSTRAINT ck_transfers_distinct_locations CHECK ((from_location_id <> to_location_id)),
    CONSTRAINT ck_transfers_status CHECK ((status IN ('draft', 'in_transit', 'received', 'cancelled')))
);

CREATE TABLE public.unit_cost_audit (
    id uuid NOT NULL,
    sku_id uuid NOT NULL,
    location_id uuid,
    po_id uuid,
    po_line_id uuid,
    old_cost_zar numeric(18,4),
    new_cost_zar numeric(18,4) NOT NULL,
    changed_by_user_id uuid NOT NULL,
    source character varying(32) NOT NULL,
    note text,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL
);

CREATE TABLE public.users (
    id uuid NOT NULL,
    team_id uuid NOT NULL,
    email public.citext NOT NULL,
    password_hash character varying NOT NULL,
    display_name character varying(255),
    role character varying(32) NOT NULL,
    is_disabled boolean DEFAULT false NOT NULL,
    created_at timestamp without time zone NOT NULL,
    updated_at timestamp without time zone NOT NULL,
    default_location_id uuid,
    token_version integer DEFAULT 0 NOT NULL,
    clerk_user_id character varying(255),
    staff_tab_session_id character varying(255),
    staff_tab_digest character varying(64)
);

CREATE TABLE public.vat201_period_events (
    id uuid NOT NULL,
    period_id uuid NOT NULL,
    action character varying(32) NOT NULL,
    snapshot_json jsonb,
    actor_user_id uuid NOT NULL,
    reason character varying(512),
    created_at timestamp without time zone NOT NULL,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL,
    CONSTRAINT ck_vat201_period_events_action CHECK ((action IN ('lock', 'reopen')))
);

CREATE TABLE public.vat201_periods (
    id uuid NOT NULL,
    period_from date NOT NULL,
    period_to date NOT NULL,
    status character varying(32) DEFAULT 'draft'::character varying NOT NULL,
    snapshot_json jsonb,
    locked_at timestamp without time zone,
    locked_by_user_id uuid,
    reopen_reason character varying(512),
    created_at timestamp without time zone NOT NULL,
    updated_at timestamp without time zone NOT NULL,
    team_id uuid DEFAULT (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid NOT NULL,
    CONSTRAINT ck_vat201_periods_status CHECK ((status IN ('draft', 'due', 'locked')))
);

ALTER TABLE ONLY public.archive_credit_note_lines
    ADD CONSTRAINT archive_credit_note_lines_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.archive_credit_notes
    ADD CONSTRAINT archive_credit_notes_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.bank_import_line_allocations
    ADD CONSTRAINT bank_import_line_allocations_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.bill_attachments
    ADD CONSTRAINT bill_attachments_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.books_period_events
    ADD CONSTRAINT books_period_events_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.cin7_import_runs
    ADD CONSTRAINT cin7_import_runs_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.clerk_webhook_events
    ADD CONSTRAINT clerk_webhook_events_pkey PRIMARY KEY (svix_id);

ALTER TABLE ONLY public.comms_messages
    ADD CONSTRAINT comms_messages_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.customer_addresses
    ADD CONSTRAINT customer_addresses_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.customer_contacts
    ADD CONSTRAINT customer_contacts_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.customer_portal_users
    ADD CONSTRAINT customer_portal_users_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.held_sale_operations
    ADD CONSTRAINT held_sale_operations_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.held_sales
    ADD CONSTRAINT held_sales_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.home_layouts
    ADD CONSTRAINT home_layouts_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.materials
    ADD CONSTRAINT materials_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.mcp_action_activity
    ADD CONSTRAINT mcp_action_activity_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.mcp_operations
    ADD CONSTRAINT mcp_operations_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.mcp_token_activity
    ADD CONSTRAINT mcp_token_activity_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.mcp_tokens
    ADD CONSTRAINT mcp_tokens_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.memberships
    ADD CONSTRAINT memberships_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.ops_commerce_acknowledgements
    ADD CONSTRAINT ops_commerce_acknowledgements_commitment_id_key UNIQUE (team_id, commitment_id);

ALTER TABLE ONLY public.ops_commerce_acknowledgements
    ADD CONSTRAINT ops_commerce_acknowledgements_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.ops_commerce_fulfillment_events
    ADD CONSTRAINT ops_commerce_fulfillment_events_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.ops_commerce_orders
    ADD CONSTRAINT ops_commerce_orders_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.ops_commerce_refund_events
    ADD CONSTRAINT ops_commerce_refund_events_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.ops_commerce_refunds
    ADD CONSTRAINT ops_commerce_refunds_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.payment_allocations
    ADD CONSTRAINT payment_allocations_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.payment_reminder_sends
    ADD CONSTRAINT payment_reminder_sends_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.payment_terms
    ADD CONSTRAINT payment_terms_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.accounts
    ADD CONSTRAINT pk_accounts PRIMARY KEY (id);

ALTER TABLE ONLY public.bank_import_lines
    ADD CONSTRAINT pk_bank_import_lines PRIMARY KEY (id);

ALTER TABLE ONLY public.bank_imports
    ADD CONSTRAINT pk_bank_imports PRIMARY KEY (id);

ALTER TABLE ONLY public.bank_rules
    ADD CONSTRAINT pk_bank_rules PRIMARY KEY (id);

ALTER TABLE ONLY public.bill_lines
    ADD CONSTRAINT pk_bill_lines PRIMARY KEY (id);

ALTER TABLE ONLY public.bills
    ADD CONSTRAINT pk_bills PRIMARY KEY (id);

ALTER TABLE ONLY public.bin_stock
    ADD CONSTRAINT pk_bin_stock PRIMARY KEY (id);

ALTER TABLE ONLY public.books_events
    ADD CONSTRAINT pk_books_events PRIMARY KEY (id);

ALTER TABLE ONLY public.books_periods
    ADD CONSTRAINT pk_books_periods PRIMARY KEY (id);

ALTER TABLE ONLY public.category_account_maps
    ADD CONSTRAINT pk_category_account_maps PRIMARY KEY (id);

ALTER TABLE ONLY public.credit_notes
    ADD CONSTRAINT pk_credit_notes PRIMARY KEY (id);

ALTER TABLE ONLY public.customers
    ADD CONSTRAINT pk_customers PRIMARY KEY (id);

ALTER TABLE ONLY public.deliveries
    ADD CONSTRAINT pk_deliveries PRIMARY KEY (id);

ALTER TABLE ONLY public.delivery_lines
    ADD CONSTRAINT pk_delivery_lines PRIMARY KEY (id);

ALTER TABLE ONLY public.document_sequences
    ADD CONSTRAINT pk_document_sequences PRIMARY KEY (id);

ALTER TABLE ONLY public.invoice_lines
    ADD CONSTRAINT pk_invoice_lines PRIMARY KEY (id);

ALTER TABLE ONLY public.journal_entries
    ADD CONSTRAINT pk_journal_entries PRIMARY KEY (id);

ALTER TABLE ONLY public.journal_lines
    ADD CONSTRAINT pk_journal_lines PRIMARY KEY (id);

ALTER TABLE ONLY public.landing_bills
    ADD CONSTRAINT pk_landing_bills PRIMARY KEY (id);

ALTER TABLE ONLY public.layby_lines
    ADD CONSTRAINT pk_layby_lines PRIMARY KEY (id);

ALTER TABLE ONLY public.layby_payments
    ADD CONSTRAINT pk_layby_payments PRIMARY KEY (id);

ALTER TABLE ONLY public.laybys
    ADD CONSTRAINT pk_laybys PRIMARY KEY (id);

ALTER TABLE ONLY public.location_bins
    ADD CONSTRAINT pk_location_bins PRIMARY KEY (id);

ALTER TABLE ONLY public.location_stock
    ADD CONSTRAINT pk_location_stock PRIMARY KEY (id);

ALTER TABLE ONLY public.locations
    ADD CONSTRAINT pk_locations PRIMARY KEY (id);

ALTER TABLE ONLY public.password_reset_tokens
    ADD CONSTRAINT pk_password_reset_tokens PRIMARY KEY (id);

ALTER TABLE ONLY public.payments
    ADD CONSTRAINT pk_payments PRIMARY KEY (id);

ALTER TABLE ONLY public.pick_allocations
    ADD CONSTRAINT pk_pick_allocations PRIMARY KEY (id);

ALTER TABLE ONLY public.pick_lines
    ADD CONSTRAINT pk_pick_lines PRIMARY KEY (id);

ALTER TABLE ONLY public.picks
    ADD CONSTRAINT pk_picks PRIMARY KEY (id);

ALTER TABLE ONLY public.po_lines
    ADD CONSTRAINT pk_po_lines PRIMARY KEY (id);

ALTER TABLE ONLY public.proformas
    ADD CONSTRAINT pk_proformas PRIMARY KEY (id);

ALTER TABLE ONLY public.purchase_orders
    ADD CONSTRAINT pk_purchase_orders PRIMARY KEY (id);

ALTER TABLE ONLY public.repeating_invoice_lines
    ADD CONSTRAINT pk_repeating_invoice_lines PRIMARY KEY (id);

ALTER TABLE ONLY public.repeating_invoices
    ADD CONSTRAINT pk_repeating_invoices PRIMARY KEY (id);

ALTER TABLE ONLY public.role_permissions
    ADD CONSTRAINT pk_role_permissions PRIMARY KEY (role_id, key);

ALTER TABLE ONLY public.roles
    ADD CONSTRAINT pk_roles PRIMARY KEY (id);

ALTER TABLE ONLY public.sku_stock
    ADD CONSTRAINT pk_sku_stock PRIMARY KEY (id);

ALTER TABLE ONLY public.skus
    ADD CONSTRAINT pk_skus PRIMARY KEY (id);

ALTER TABLE ONLY public.stock_adjustment_lines
    ADD CONSTRAINT pk_stock_adjustment_lines PRIMARY KEY (id);

ALTER TABLE ONLY public.stock_adjustments
    ADD CONSTRAINT pk_stock_adjustments PRIMARY KEY (id);

ALTER TABLE ONLY public.stock_return_lines
    ADD CONSTRAINT pk_stock_return_lines PRIMARY KEY (id);

ALTER TABLE ONLY public.stock_returns
    ADD CONSTRAINT pk_stock_returns PRIMARY KEY (id);

ALTER TABLE ONLY public.stocktake_lines
    ADD CONSTRAINT pk_stocktake_lines PRIMARY KEY (id);

ALTER TABLE ONLY public.stocktakes
    ADD CONSTRAINT pk_stocktakes PRIMARY KEY (id);

ALTER TABLE ONLY public.suppliers
    ADD CONSTRAINT pk_suppliers PRIMARY KEY (id);

ALTER TABLE ONLY public.tax_invoices
    ADD CONSTRAINT pk_tax_invoices PRIMARY KEY (id);

ALTER TABLE ONLY public.teams
    ADD CONSTRAINT pk_teams PRIMARY KEY (id);

ALTER TABLE ONLY public.transfer_lines
    ADD CONSTRAINT pk_transfer_lines PRIMARY KEY (id);

ALTER TABLE ONLY public.transfers
    ADD CONSTRAINT pk_transfers PRIMARY KEY (id);

ALTER TABLE ONLY public.users
    ADD CONSTRAINT pk_users PRIMARY KEY (id);

ALTER TABLE ONLY public.vat201_period_events
    ADD CONSTRAINT pk_vat201_period_events PRIMARY KEY (id);

ALTER TABLE ONLY public.vat201_periods
    ADD CONSTRAINT pk_vat201_periods PRIMARY KEY (id);

ALTER TABLE ONLY public.portal_access
    ADD CONSTRAINT portal_access_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.portal_access
    ADD CONSTRAINT portal_access_portal_user_id_key UNIQUE (portal_user_id);

ALTER TABLE ONLY public.portal_invitations
    ADD CONSTRAINT portal_invitations_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.portal_invitations
    ADD CONSTRAINT portal_invitations_token_hash_key UNIQUE (token_hash);

ALTER TABLE ONLY public.price_list_items
    ADD CONSTRAINT price_list_items_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.price_lists
    ADD CONSTRAINT price_lists_name_key UNIQUE (team_id, name);

ALTER TABLE ONLY public.price_lists
    ADD CONSTRAINT price_lists_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.product_group_variants
    ADD CONSTRAINT product_group_variants_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.product_groups
    ADD CONSTRAINT product_groups_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.quote_lines
    ADD CONSTRAINT quote_lines_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.quotes
    ADD CONSTRAINT quotes_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.record_workspace_batches
    ADD CONSTRAINT record_workspace_batches_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.release_migration_receipts
    ADD CONSTRAINT release_migration_receipts_pkey PRIMARY KEY (source_commit);

ALTER TABLE ONLY public.sales_order_lines
    ADD CONSTRAINT sales_order_lines_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.sales_order_payments
    ADD CONSTRAINT sales_order_payments_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.sales_orders
    ADD CONSTRAINT sales_orders_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.sales_staff
    ADD CONSTRAINT sales_staff_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.sku_bom_lines
    ADD CONSTRAINT sku_bom_lines_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.sku_categories
    ADD CONSTRAINT sku_categories_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.sku_materials
    ADD CONSTRAINT sku_materials_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.sku_supplier_prices
    ADD CONSTRAINT sku_supplier_prices_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.stock_reservation_changes
    ADD CONSTRAINT stock_reservation_changes_pkey PRIMARY KEY (team_id, sku_id);

ALTER TABLE ONLY public.stock_reservations
    ADD CONSTRAINT stock_reservations_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.storefront_stock_request_reports
    ADD CONSTRAINT storefront_stock_request_reports_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.supplier_addresses
    ADD CONSTRAINT supplier_addresses_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.supplier_contacts
    ADD CONSTRAINT supplier_contacts_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.tax_rules
    ADD CONSTRAINT tax_rules_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.team_settings
    ADD CONSTRAINT team_settings_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.tenant_invitations
    ADD CONSTRAINT tenant_invitations_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.tenant_provisioning_attempts
    ADD CONSTRAINT tenant_provisioning_attempts_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.tenant_provisioning_attempts
    ADD CONSTRAINT tenant_provisioning_attempts_slug_key UNIQUE (slug);

ALTER TABLE ONLY public.customers
    ADD CONSTRAINT tenant_ref_0268add5097ba253 UNIQUE (team_id, id);

ALTER TABLE ONLY public.price_lists
    ADD CONSTRAINT tenant_ref_02c6b37d7ea16a94 UNIQUE (team_id, id);

ALTER TABLE ONLY public.comms_messages
    ADD CONSTRAINT tenant_ref_031f4c8cca465643 UNIQUE (team_id, id);

ALTER TABLE ONLY public.sales_orders
    ADD CONSTRAINT tenant_ref_193e762a53fcf6f2 UNIQUE (team_id, id);

ALTER TABLE ONLY public.product_groups
    ADD CONSTRAINT tenant_ref_212703e3c21e00ad UNIQUE (team_id, id);

ALTER TABLE ONLY public.laybys
    ADD CONSTRAINT tenant_ref_2b93e834a63ef89b UNIQUE (team_id, id);

ALTER TABLE ONLY public.archive_credit_notes
    ADD CONSTRAINT tenant_ref_2dd943b01110f2b9 UNIQUE (team_id, id);

ALTER TABLE ONLY public.stock_adjustments
    ADD CONSTRAINT tenant_ref_2e729873c60a0668 UNIQUE (team_id, id);

ALTER TABLE ONLY public.cin7_import_runs
    ADD CONSTRAINT tenant_ref_2ef2a1c51f1e2261 UNIQUE (team_id, id);

ALTER TABLE ONLY public.stock_returns
    ADD CONSTRAINT tenant_ref_3c0e38279495d816 UNIQUE (team_id, id);

ALTER TABLE ONLY public.transfers
    ADD CONSTRAINT tenant_ref_4173ac2b1c2e4d33 UNIQUE (team_id, id);

ALTER TABLE ONLY public.locations
    ADD CONSTRAINT tenant_ref_44b02d2d419d13fa UNIQUE (team_id, id);

ALTER TABLE ONLY public.pick_lines
    ADD CONSTRAINT tenant_ref_4f15b5653e79b100 UNIQUE (team_id, id);

ALTER TABLE ONLY public.invoice_lines
    ADD CONSTRAINT tenant_ref_549986af2d264137 UNIQUE (team_id, id);

ALTER TABLE ONLY public.quotes
    ADD CONSTRAINT tenant_ref_5a3fe5b21c5fdf55 UNIQUE (team_id, id);

ALTER TABLE ONLY public.stocktakes
    ADD CONSTRAINT tenant_ref_6056efb3d11d7319 UNIQUE (team_id, id);

ALTER TABLE ONLY public.ops_commerce_refunds
    ADD CONSTRAINT tenant_ref_658273017a6099ad UNIQUE (team_id, id);

ALTER TABLE ONLY public.payments
    ADD CONSTRAINT tenant_ref_6a88549e083b00bf UNIQUE (team_id, id);

ALTER TABLE ONLY public.repeating_invoices
    ADD CONSTRAINT tenant_ref_763a5f937d2c69ca UNIQUE (team_id, id);

ALTER TABLE ONLY public.purchase_orders
    ADD CONSTRAINT tenant_ref_766ddee488703f86 UNIQUE (team_id, id);

ALTER TABLE ONLY public.accounts
    ADD CONSTRAINT tenant_ref_7e3fc3574ef21295 UNIQUE (team_id, id);

ALTER TABLE ONLY public.journal_entries
    ADD CONSTRAINT tenant_ref_8b7c87feb3a9afad UNIQUE (team_id, id);

ALTER TABLE ONLY public.bank_import_lines
    ADD CONSTRAINT tenant_ref_8db0002e3d00eb10 UNIQUE (team_id, id);

ALTER TABLE ONLY public.skus
    ADD CONSTRAINT tenant_ref_98637b39326f81e4 UNIQUE (team_id, id);

ALTER TABLE ONLY public.bank_imports
    ADD CONSTRAINT tenant_ref_aafd4632544a64a9 UNIQUE (team_id, id);

ALTER TABLE ONLY public.ops_commerce_orders
    ADD CONSTRAINT tenant_ref_b4ed44ac91b44190 UNIQUE (team_id, id);

ALTER TABLE ONLY public.vat201_periods
    ADD CONSTRAINT tenant_ref_b9671089ae9c3afb UNIQUE (team_id, id);

ALTER TABLE ONLY public.proformas
    ADD CONSTRAINT tenant_ref_bd24bace943f8085 UNIQUE (team_id, id);

ALTER TABLE ONLY public.suppliers
    ADD CONSTRAINT tenant_ref_c5ad910dff020b2c UNIQUE (team_id, id);

ALTER TABLE ONLY public.tax_invoices
    ADD CONSTRAINT tenant_ref_cb9511a442b5ec8c UNIQUE (team_id, id);

ALTER TABLE ONLY public.po_lines
    ADD CONSTRAINT tenant_ref_d9655a29a8634e18 UNIQUE (team_id, id);

ALTER TABLE ONLY public.picks
    ADD CONSTRAINT tenant_ref_e1fa2b5238cd90b5 UNIQUE (team_id, id);

ALTER TABLE ONLY public.credit_notes
    ADD CONSTRAINT tenant_ref_e1fc7c86c2f59104 UNIQUE (team_id, id);

ALTER TABLE ONLY public.roles
    ADD CONSTRAINT tenant_ref_ebe1b6fe948066a9 UNIQUE (team_id, id);

ALTER TABLE ONLY public.deliveries
    ADD CONSTRAINT tenant_ref_ecf30891882162d0 UNIQUE (team_id, id);

ALTER TABLE ONLY public.bills
    ADD CONSTRAINT tenant_ref_f9965487a92ceef8 UNIQUE (team_id, id);

ALTER TABLE ONLY public.sales_order_lines
    ADD CONSTRAINT tenant_ref_fadb1b2f6adbc623 UNIQUE (team_id, id);

ALTER TABLE ONLY public.location_bins
    ADD CONSTRAINT tenant_ref_fb483005d22eeda7 UNIQUE (team_id, id);

ALTER TABLE ONLY public.till_baskets
    ADD CONSTRAINT till_baskets_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.unit_cost_audit
    ADD CONSTRAINT unit_cost_audit_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.accounts
    ADD CONSTRAINT uq_accounts_code UNIQUE (team_id, code);

ALTER TABLE ONLY public.archive_credit_notes
    ADD CONSTRAINT uq_archive_credit_notes_number UNIQUE (team_id, document_number);

ALTER TABLE ONLY public.bank_import_line_allocations
    ADD CONSTRAINT uq_bank_import_line_allocations_line_payment UNIQUE (team_id, line_id, payment_id);

ALTER TABLE ONLY public.bank_rules
    ADD CONSTRAINT uq_bank_rules_bank_account_id_pattern UNIQUE (team_id, bank_account_id, pattern);

ALTER TABLE ONLY public.bills
    ADD CONSTRAINT uq_bills_bill_number UNIQUE (team_id, bill_number);

ALTER TABLE ONLY public.bin_stock
    ADD CONSTRAINT uq_bin_stock_sku_bin UNIQUE (team_id, sku_id, bin_id);

ALTER TABLE ONLY public.books_periods
    ADD CONSTRAINT uq_books_periods_period_from_period_to UNIQUE (team_id, period_from, period_to);

ALTER TABLE ONLY public.books_periods
    ADD CONSTRAINT uq_books_periods_team_id_id UNIQUE (team_id, id);

ALTER TABLE ONLY public.category_account_maps
    ADD CONSTRAINT uq_category_account_maps_category UNIQUE (team_id, category);

ALTER TABLE ONLY public.credit_notes
    ADD CONSTRAINT uq_credit_notes_credit_note_number UNIQUE (team_id, credit_note_number);

ALTER TABLE ONLY public.credit_notes
    ADD CONSTRAINT uq_credit_notes_invoice_id UNIQUE (team_id, invoice_id);

ALTER TABLE ONLY public.customer_addresses
    ADD CONSTRAINT uq_customer_addresses_key UNIQUE (team_id, customer_id, natural_key);

ALTER TABLE ONLY public.customer_contacts
    ADD CONSTRAINT uq_customer_contacts_key UNIQUE (team_id, customer_id, natural_key);

ALTER TABLE ONLY public.customer_portal_users
    ADD CONSTRAINT uq_customer_portal_users_email UNIQUE (team_id, email);

ALTER TABLE ONLY public.customer_portal_users
    ADD CONSTRAINT uq_customer_portal_users_team_id_id UNIQUE (team_id, id);

ALTER TABLE ONLY public.deliveries
    ADD CONSTRAINT uq_deliveries_delivery_number UNIQUE (team_id, delivery_number);

ALTER TABLE ONLY public.document_sequences
    ADD CONSTRAINT uq_document_sequences_team_doc_type UNIQUE (team_id, doc_type);

ALTER TABLE ONLY public.held_sale_operations
    ADD CONSTRAINT uq_held_sale_operations_scope UNIQUE (team_id, location_id, actor_id, action, operation_id);

ALTER TABLE ONLY public.home_layouts
    ADD CONSTRAINT uq_home_layouts_team_user UNIQUE (team_id, user_id);

ALTER TABLE ONLY public.journal_entries
    ADD CONSTRAINT uq_journal_entries_journal_number UNIQUE (team_id, journal_number);

ALTER TABLE ONLY public.landing_bills
    ADD CONSTRAINT uq_landing_bills_po_kind UNIQUE (team_id, po_id, kind);

ALTER TABLE ONLY public.laybys
    ADD CONSTRAINT uq_laybys_layby_number UNIQUE (team_id, layby_number);

ALTER TABLE ONLY public.location_stock
    ADD CONSTRAINT uq_location_stock_sku_location UNIQUE (team_id, sku_id, location_id);

ALTER TABLE ONLY public.materials
    ADD CONSTRAINT uq_materials_team_id_id UNIQUE (team_id, id);

ALTER TABLE ONLY public.mcp_operations
    ADD CONSTRAINT uq_mcp_operations_request UNIQUE (team_id, token_id, request_id);

ALTER TABLE ONLY public.mcp_tokens
    ADD CONSTRAINT uq_mcp_tokens_owner_id UNIQUE (team_id, user_id, id);

ALTER TABLE ONLY public.mcp_tokens
    ADD CONSTRAINT uq_mcp_tokens_team_digest UNIQUE (team_id, digest);

ALTER TABLE ONLY public.memberships
    ADD CONSTRAINT uq_memberships_user_team UNIQUE (user_id, team_id);

ALTER TABLE ONLY public.ops_commerce_fulfillment_events
    ADD CONSTRAINT uq_ops_commerce_fulfillment_event_revision UNIQUE (team_id, handoff_id, revision);

ALTER TABLE ONLY public.ops_commerce_orders
    ADD CONSTRAINT uq_ops_commerce_order_identity UNIQUE (team_id, company_id, channel, external_order_id);

ALTER TABLE ONLY public.ops_commerce_orders
    ADD CONSTRAINT uq_ops_commerce_payment_identity UNIQUE (team_id, company_id, channel, external_payment_id);

ALTER TABLE ONLY public.ops_commerce_refund_events
    ADD CONSTRAINT uq_ops_commerce_refund_events_event_key UNIQUE (team_id, event_key);

ALTER TABLE ONLY public.ops_commerce_refund_events
    ADD CONSTRAINT uq_ops_commerce_refund_events_webhook_id UNIQUE (team_id, webhook_id);

ALTER TABLE ONLY public.ops_commerce_refunds
    ADD CONSTRAINT uq_ops_commerce_refund_key UNIQUE (team_id, handoff_id, idempotency_key);

ALTER TABLE ONLY public.ops_commerce_refunds
    ADD CONSTRAINT uq_ops_commerce_refund_provider_id UNIQUE (team_id, provider_refund_id);

ALTER TABLE ONLY public.password_reset_tokens
    ADD CONSTRAINT uq_password_reset_tokens_token_hash UNIQUE (token_hash);

ALTER TABLE ONLY public.payment_reminder_sends
    ADD CONSTRAINT uq_payment_reminder_sends_invoice_offset UNIQUE (team_id, invoice_id, offset_days);

ALTER TABLE ONLY public.payment_terms
    ADD CONSTRAINT uq_payment_terms_name UNIQUE (team_id, name);

ALTER TABLE ONLY public.payments
    ADD CONSTRAINT uq_payments_payment_number UNIQUE (team_id, payment_number);

ALTER TABLE ONLY public.payments
    ADD CONSTRAINT uq_payments_team_id_id UNIQUE (team_id, id);

ALTER TABLE ONLY public.picks
    ADD CONSTRAINT uq_picks_number UNIQUE (team_id, number);

ALTER TABLE ONLY public.portal_access
    ADD CONSTRAINT uq_portal_access_subject_organisation UNIQUE (clerk_user_id, organisation_id);

ALTER TABLE ONLY public.price_list_items
    ADD CONSTRAINT uq_price_list_items_list_sku UNIQUE (team_id, price_list_id, sku_id);

ALTER TABLE ONLY public.product_group_variants
    ADD CONSTRAINT uq_product_group_variants_combination UNIQUE (team_id, product_group_id, option_signature);

ALTER TABLE ONLY public.product_group_variants
    ADD CONSTRAINT uq_product_group_variants_sku UNIQUE (team_id, source_sku_id);

ALTER TABLE ONLY public.proformas
    ADD CONSTRAINT uq_proformas_supplier_invoice UNIQUE (team_id, supplier_id, invoice_number);

ALTER TABLE ONLY public.purchase_orders
    ADD CONSTRAINT uq_purchase_orders_po_number UNIQUE (team_id, po_number);

ALTER TABLE ONLY public.quotes
    ADD CONSTRAINT uq_quotes_quote_number UNIQUE (team_id, quote_number);

ALTER TABLE ONLY public.record_workspace_batches
    ADD CONSTRAINT uq_record_workspace_batch_request UNIQUE (team_id, actor_user_id, request_id);

ALTER TABLE ONLY public.roles
    ADD CONSTRAINT uq_roles_slug UNIQUE (team_id, slug);

ALTER TABLE ONLY public.sales_orders
    ADD CONSTRAINT uq_sales_orders_so_number UNIQUE (team_id, so_number);

ALTER TABLE ONLY public.sales_staff
    ADD CONSTRAINT uq_sales_staff_team_id_id UNIQUE (team_id, id);

ALTER TABLE ONLY public.sku_bom_lines
    ADD CONSTRAINT uq_sku_bom_lines_parent_component UNIQUE (team_id, parent_sku_id, component_sku_id);

ALTER TABLE ONLY public.sku_categories
    ADD CONSTRAINT uq_sku_categories_team_id_id UNIQUE (team_id, id);

ALTER TABLE ONLY public.sku_categories
    ADD CONSTRAINT uq_sku_categories_team_id_id_parent UNIQUE (team_id, id, parent_id);

ALTER TABLE ONLY public.sku_materials
    ADD CONSTRAINT uq_sku_materials_sku_material UNIQUE (team_id, sku_id, material_id);

ALTER TABLE ONLY public.sku_materials
    ADD CONSTRAINT uq_sku_materials_team_id_id UNIQUE (team_id, id);

ALTER TABLE ONLY public.sku_stock
    ADD CONSTRAINT uq_sku_stock_sku_id UNIQUE (team_id, sku_id);

ALTER TABLE ONLY public.sku_supplier_prices
    ADD CONSTRAINT uq_sku_supplier_prices_sku_supplier UNIQUE (team_id, sku_id, supplier_id);

ALTER TABLE ONLY public.skus
    ADD CONSTRAINT uq_skus_made_to_order_offer_id UNIQUE (team_id, made_to_order_offer_id);

ALTER TABLE ONLY public.skus
    ADD CONSTRAINT uq_skus_our_barcode UNIQUE (team_id, our_barcode);

ALTER TABLE ONLY public.skus
    ADD CONSTRAINT uq_skus_our_ref UNIQUE (team_id, our_ref);

ALTER TABLE ONLY public.stock_reservations
    ADD CONSTRAINT uq_stock_reservations_holder_sku UNIQUE (team_id, holder_kind, holder_id, sku_id);

ALTER TABLE ONLY public.stock_returns
    ADD CONSTRAINT uq_stock_returns_return_number UNIQUE (team_id, return_number);

ALTER TABLE ONLY public.stocktake_lines
    ADD CONSTRAINT uq_stocktake_lines_stocktake_sku UNIQUE (team_id, stocktake_id, sku_id);

ALTER TABLE ONLY public.storefront_stock_request_reports
    ADD CONSTRAINT uq_storefront_stock_request_reports_team UNIQUE (team_id);

ALTER TABLE ONLY public.supplier_addresses
    ADD CONSTRAINT uq_supplier_addresses_key UNIQUE (team_id, supplier_id, natural_key);

ALTER TABLE ONLY public.supplier_contacts
    ADD CONSTRAINT uq_supplier_contacts_key UNIQUE (team_id, supplier_id, natural_key);

ALTER TABLE ONLY public.suppliers
    ADD CONSTRAINT uq_suppliers_team_id_id UNIQUE (team_id, id);

ALTER TABLE ONLY public.tax_invoices
    ADD CONSTRAINT uq_tax_invoices_invoice_number UNIQUE (team_id, invoice_number);

ALTER TABLE ONLY public.tax_rules
    ADD CONSTRAINT uq_tax_rules_name UNIQUE (team_id, name);

ALTER TABLE ONLY public.team_settings
    ADD CONSTRAINT uq_team_settings_team_id UNIQUE (team_id);

ALTER TABLE ONLY public.teams
    ADD CONSTRAINT uq_teams_clerk_org_id UNIQUE (clerk_org_id);

ALTER TABLE ONLY public.teams
    ADD CONSTRAINT uq_teams_slug UNIQUE (slug);

ALTER TABLE ONLY public.till_baskets
    ADD CONSTRAINT uq_till_baskets_user_showroom UNIQUE (team_id, location_id, user_id);

ALTER TABLE ONLY public.transfers
    ADD CONSTRAINT uq_transfers_transfer_number UNIQUE (team_id, transfer_number);

ALTER TABLE ONLY public.users
    ADD CONSTRAINT uq_users_clerk_user_id UNIQUE (clerk_user_id);

ALTER TABLE ONLY public.users
    ADD CONSTRAINT uq_users_email UNIQUE (email);

ALTER TABLE ONLY public.vat201_periods
    ADD CONSTRAINT uq_vat201_periods_period_from_period_to UNIQUE (team_id, period_from, period_to);

CREATE INDEX ix_accounts_team_id ON public.accounts USING btree (team_id);

CREATE INDEX ix_archive_credit_note_lines_credit_note_id ON public.archive_credit_note_lines USING btree (credit_note_id);

CREATE INDEX ix_archive_credit_note_lines_sku_id ON public.archive_credit_note_lines USING btree (sku_id);

CREATE INDEX ix_archive_credit_note_lines_team_id ON public.archive_credit_note_lines USING btree (team_id);

CREATE INDEX ix_archive_credit_notes_customer_id ON public.archive_credit_notes USING btree (customer_id);

CREATE INDEX ix_archive_credit_notes_issue_date ON public.archive_credit_notes USING btree (issue_date);

CREATE INDEX ix_archive_credit_notes_team_id ON public.archive_credit_notes USING btree (team_id);

CREATE INDEX ix_bank_import_line_allocations_line_id ON public.bank_import_line_allocations USING btree (line_id);

CREATE INDEX ix_bank_import_line_allocations_payment_id ON public.bank_import_line_allocations USING btree (payment_id);

CREATE INDEX ix_bank_import_line_allocations_team_id ON public.bank_import_line_allocations USING btree (team_id);

CREATE INDEX ix_bank_import_lines_import_id ON public.bank_import_lines USING btree (import_id);

CREATE INDEX ix_bank_import_lines_matched_journal_id ON public.bank_import_lines USING btree (matched_journal_id);

CREATE INDEX ix_bank_import_lines_matched_payment_id ON public.bank_import_lines USING btree (matched_payment_id);

CREATE INDEX ix_bank_import_lines_team_id ON public.bank_import_lines USING btree (team_id);

CREATE INDEX ix_bank_imports_account_id ON public.bank_imports USING btree (account_id);

CREATE INDEX ix_bank_imports_team_id ON public.bank_imports USING btree (team_id);

CREATE INDEX ix_bank_rules_bank_account_id ON public.bank_rules USING btree (bank_account_id);

CREATE INDEX ix_bank_rules_target_account_id ON public.bank_rules USING btree (target_account_id);

CREATE INDEX ix_bank_rules_team_id ON public.bank_rules USING btree (team_id);

CREATE INDEX ix_bill_attachments_bill_id ON public.bill_attachments USING btree (bill_id);

CREATE INDEX ix_bill_attachments_team_id ON public.bill_attachments USING btree (team_id);

CREATE INDEX ix_bill_lines_bill_id ON public.bill_lines USING btree (bill_id);

CREATE INDEX ix_bill_lines_team_id ON public.bill_lines USING btree (team_id);

CREATE INDEX ix_bills_supplier_id ON public.bills USING btree (supplier_id);

CREATE INDEX ix_bills_team_id ON public.bills USING btree (team_id);

CREATE INDEX ix_bin_stock_bin_id ON public.bin_stock USING btree (bin_id);

CREATE INDEX ix_bin_stock_sku_id ON public.bin_stock USING btree (sku_id);

CREATE INDEX ix_bin_stock_team_id ON public.bin_stock USING btree (team_id);

CREATE INDEX ix_books_events_actor_user_id ON public.books_events USING btree (actor_user_id);

CREATE INDEX ix_books_events_document_id ON public.books_events USING btree (document_id);

CREATE INDEX ix_books_events_team_id ON public.books_events USING btree (team_id);

CREATE INDEX ix_books_period_events_actor_user_id ON public.books_period_events USING btree (actor_user_id);

CREATE INDEX ix_books_period_events_period_id ON public.books_period_events USING btree (period_id);

CREATE INDEX ix_books_period_events_team_id ON public.books_period_events USING btree (team_id);

CREATE INDEX ix_books_periods_locked_by_user_id ON public.books_periods USING btree (locked_by_user_id);

CREATE INDEX ix_books_periods_team_id ON public.books_periods USING btree (team_id);

CREATE INDEX ix_category_account_maps_team_id ON public.category_account_maps USING btree (team_id);

CREATE INDEX ix_cin7_import_runs_created_at ON public.cin7_import_runs USING btree (created_at);

CREATE INDEX ix_cin7_import_runs_dry_run_id ON public.cin7_import_runs USING btree (dry_run_id);

CREATE INDEX ix_cin7_import_runs_file_sha256 ON public.cin7_import_runs USING btree (file_sha256);

CREATE INDEX ix_cin7_import_runs_team_id ON public.cin7_import_runs USING btree (team_id);

CREATE INDEX ix_cin7_import_runs_user_id ON public.cin7_import_runs USING btree (user_id);

CREATE INDEX ix_comms_messages_actor_user_id ON public.comms_messages USING btree (actor_user_id);

CREATE INDEX ix_comms_messages_created_at ON public.comms_messages USING btree (created_at);

CREATE INDEX ix_comms_messages_document ON public.comms_messages USING btree (document_type, document_id);

CREATE INDEX ix_comms_messages_team_id ON public.comms_messages USING btree (team_id);

CREATE INDEX ix_credit_notes_invoice_id ON public.credit_notes USING btree (invoice_id);

CREATE INDEX ix_credit_notes_team_id ON public.credit_notes USING btree (team_id);

CREATE INDEX ix_customer_addresses_customer_id ON public.customer_addresses USING btree (customer_id);

CREATE INDEX ix_customer_addresses_team_id ON public.customer_addresses USING btree (team_id);

CREATE INDEX ix_customer_contacts_customer_id ON public.customer_contacts USING btree (customer_id);

CREATE INDEX ix_customer_contacts_team_id ON public.customer_contacts USING btree (team_id);

CREATE INDEX ix_customer_portal_users_customer_id ON public.customer_portal_users USING btree (customer_id);

CREATE INDEX ix_customer_portal_users_team_id ON public.customer_portal_users USING btree (team_id);

CREATE INDEX ix_customers_email_trgm ON public.customers USING gin (email public.gin_trgm_ops);

CREATE UNIQUE INDEX ix_customers_name_lower ON public.customers USING btree (team_id, lower((name)::text));

CREATE INDEX ix_customers_name_trgm ON public.customers USING gin (name public.gin_trgm_ops);

CREATE INDEX ix_customers_phone_national_trgm ON public.customers USING gin (phone_national public.gin_trgm_ops);

CREATE INDEX ix_customers_price_list_id ON public.customers USING btree (price_list_id);

CREATE INDEX ix_customers_team_id ON public.customers USING btree (team_id);

CREATE INDEX ix_customers_team_id_is_archived ON public.customers USING btree (team_id, is_archived);

CREATE INDEX ix_deliveries_created_by_user_id ON public.deliveries USING btree (created_by_user_id);

CREATE INDEX ix_deliveries_invoice_id ON public.deliveries USING btree (invoice_id);

CREATE INDEX ix_deliveries_layby_id ON public.deliveries USING btree (layby_id);

CREATE INDEX ix_deliveries_location_id ON public.deliveries USING btree (location_id);

CREATE INDEX ix_deliveries_sales_order_id ON public.deliveries USING btree (sales_order_id);

CREATE INDEX ix_deliveries_team_id ON public.deliveries USING btree (team_id);

CREATE INDEX ix_delivery_lines_delivery_id ON public.delivery_lines USING btree (delivery_id);

CREATE INDEX ix_delivery_lines_team_id ON public.delivery_lines USING btree (team_id);

CREATE INDEX ix_document_sequences_team_id ON public.document_sequences USING btree (team_id);

CREATE INDEX ix_held_sale_operations_expiry ON public.held_sale_operations USING btree (team_id, location_id, expires_at);

CREATE INDEX ix_held_sale_operations_team_id ON public.held_sale_operations USING btree (team_id);

CREATE INDEX ix_held_sales_showroom_held_at ON public.held_sales USING btree (team_id, location_id, held_at);

CREATE INDEX ix_held_sales_team_id ON public.held_sales USING btree (team_id);

CREATE INDEX ix_home_layouts_team_id ON public.home_layouts USING btree (team_id);

CREATE INDEX ix_invoice_lines_invoice_id ON public.invoice_lines USING btree (invoice_id);

CREATE INDEX ix_invoice_lines_team_id ON public.invoice_lines USING btree (team_id);

CREATE INDEX ix_journal_entries_document_id ON public.journal_entries USING btree (document_id);

CREATE INDEX ix_journal_entries_team_id ON public.journal_entries USING btree (team_id);

CREATE INDEX ix_journal_lines_account_id ON public.journal_lines USING btree (account_id);

CREATE INDEX ix_journal_lines_entry_id ON public.journal_lines USING btree (entry_id);

CREATE INDEX ix_journal_lines_team_id ON public.journal_lines USING btree (team_id);

CREATE INDEX ix_landing_bills_po_id ON public.landing_bills USING btree (po_id);

CREATE INDEX ix_landing_bills_team_id ON public.landing_bills USING btree (team_id);

CREATE INDEX ix_layby_lines_layby_id ON public.layby_lines USING btree (layby_id);

CREATE INDEX ix_layby_lines_team_id ON public.layby_lines USING btree (team_id);

CREATE INDEX ix_layby_payments_layby_id ON public.layby_payments USING btree (layby_id);

CREATE INDEX ix_layby_payments_team_id ON public.layby_payments USING btree (team_id);

CREATE INDEX ix_laybys_created_by_user_id ON public.laybys USING btree (created_by_user_id);

CREATE INDEX ix_laybys_customer_id ON public.laybys USING btree (customer_id);

CREATE INDEX ix_laybys_invoice_id ON public.laybys USING btree (invoice_id);

CREATE INDEX ix_laybys_location_id ON public.laybys USING btree (location_id);

CREATE INDEX ix_laybys_team_id ON public.laybys USING btree (team_id);

CREATE INDEX ix_location_bins_location_id ON public.location_bins USING btree (location_id);

CREATE INDEX ix_location_bins_team_id ON public.location_bins USING btree (team_id);

CREATE INDEX ix_location_stock_location_id ON public.location_stock USING btree (location_id);

CREATE INDEX ix_location_stock_sku_id ON public.location_stock USING btree (sku_id);

CREATE INDEX ix_location_stock_team_id ON public.location_stock USING btree (team_id);

CREATE UNIQUE INDEX ix_locations_name_active_lower ON public.locations USING btree (team_id, lower((name)::text)) WHERE (NOT is_archived);

CREATE INDEX ix_locations_team_id ON public.locations USING btree (team_id);

CREATE UNIQUE INDEX ix_materials_name_active_lower ON public.materials USING btree (team_id, lower((name)::text)) WHERE (NOT is_archived);

CREATE INDEX ix_materials_team_id ON public.materials USING btree (team_id);

CREATE INDEX ix_mcp_action_activity_owner_time ON public.mcp_action_activity USING btree (team_id, user_id, occurred_at);

CREATE INDEX ix_mcp_action_activity_team_id ON public.mcp_action_activity USING btree (team_id);

CREATE INDEX ix_mcp_operations_team_id ON public.mcp_operations USING btree (team_id);

CREATE INDEX ix_mcp_token_activity_owner_time ON public.mcp_token_activity USING btree (team_id, user_id, occurred_at);

CREATE INDEX ix_mcp_token_activity_team_id ON public.mcp_token_activity USING btree (team_id);

CREATE INDEX ix_mcp_tokens_owner_created ON public.mcp_tokens USING btree (team_id, user_id, created_at);

CREATE INDEX ix_mcp_tokens_team_id ON public.mcp_tokens USING btree (team_id);

CREATE INDEX ix_ops_commerce_acknowledgements_source_sku_id ON public.ops_commerce_acknowledgements USING btree (source_sku_id);

CREATE INDEX ix_ops_commerce_acknowledgements_team_id ON public.ops_commerce_acknowledgements USING btree (team_id);

CREATE INDEX ix_ops_commerce_fulfillment_events_pending ON public.ops_commerce_fulfillment_events USING btree (company_id, occurred_at) WHERE (acknowledged_at IS NULL);

CREATE INDEX ix_ops_commerce_fulfillment_events_team_id ON public.ops_commerce_fulfillment_events USING btree (team_id);

CREATE INDEX ix_ops_commerce_orders_created_at ON public.ops_commerce_orders USING btree (created_at);

CREATE INDEX ix_ops_commerce_orders_team_id ON public.ops_commerce_orders USING btree (team_id);

CREATE INDEX ix_ops_commerce_refund_events_team_id ON public.ops_commerce_refund_events USING btree (team_id);

CREATE INDEX ix_ops_commerce_refunds_open ON public.ops_commerce_refunds USING btree (handoff_id, created_at) WHERE (status IN ('requested', 'dispatching', 'unknown', 'pending'));

CREATE INDEX ix_ops_commerce_refunds_team_id ON public.ops_commerce_refunds USING btree (team_id);

CREATE INDEX ix_password_reset_tokens_user_id ON public.password_reset_tokens USING btree (user_id);

CREATE INDEX ix_payment_allocations_bill_id ON public.payment_allocations USING btree (bill_id);

CREATE INDEX ix_payment_allocations_invoice_id ON public.payment_allocations USING btree (invoice_id);

CREATE INDEX ix_payment_allocations_payment_id ON public.payment_allocations USING btree (payment_id);

CREATE INDEX ix_payment_allocations_team_id ON public.payment_allocations USING btree (team_id);

CREATE INDEX ix_payment_reminder_sends_invoice_id ON public.payment_reminder_sends USING btree (invoice_id);

CREATE INDEX ix_payment_reminder_sends_team_id ON public.payment_reminder_sends USING btree (team_id);

CREATE INDEX ix_payment_terms_team_id ON public.payment_terms USING btree (team_id);

CREATE INDEX ix_payments_bill_id ON public.payments USING btree (bill_id);

CREATE INDEX ix_payments_customer_id ON public.payments USING btree (customer_id);

CREATE INDEX ix_payments_invoice_id ON public.payments USING btree (invoice_id);

CREATE INDEX ix_payments_supplier_id ON public.payments USING btree (supplier_id);

CREATE INDEX ix_payments_team_id ON public.payments USING btree (team_id);

CREATE INDEX ix_payments_team_paid_on ON public.payments USING btree (team_id, paid_on);

CREATE INDEX ix_pick_allocations_location_id ON public.pick_allocations USING btree (location_id);

CREATE INDEX ix_pick_allocations_pick_line_id ON public.pick_allocations USING btree (pick_line_id);

CREATE INDEX ix_pick_allocations_team_id ON public.pick_allocations USING btree (team_id);

CREATE INDEX ix_pick_lines_pick_id ON public.pick_lines USING btree (pick_id);

CREATE INDEX ix_pick_lines_team_id ON public.pick_lines USING btree (team_id);

CREATE INDEX ix_picks_invoice_id ON public.picks USING btree (invoice_id);

CREATE INDEX ix_picks_kit_sku_id ON public.picks USING btree (kit_sku_id);

CREATE INDEX ix_picks_sales_order_line_id ON public.picks USING btree (sales_order_line_id);

CREATE INDEX ix_picks_team_id ON public.picks USING btree (team_id);

CREATE INDEX ix_po_lines_po_id ON public.po_lines USING btree (po_id);

CREATE INDEX ix_po_lines_sku_id ON public.po_lines USING btree (sku_id);

CREATE INDEX ix_po_lines_team_id ON public.po_lines USING btree (team_id);

CREATE INDEX ix_portal_access_clerk_user_id ON public.portal_access USING btree (clerk_user_id);

CREATE INDEX ix_price_list_items_price_list_id ON public.price_list_items USING btree (price_list_id);

CREATE INDEX ix_price_list_items_sku_id ON public.price_list_items USING btree (sku_id);

CREATE INDEX ix_price_list_items_team_id ON public.price_list_items USING btree (team_id);

CREATE INDEX ix_price_lists_team_id ON public.price_lists USING btree (team_id);

CREATE INDEX ix_price_lists_team_id_is_archived ON public.price_lists USING btree (team_id, is_archived);

CREATE INDEX ix_product_group_variants_group_id ON public.product_group_variants USING btree (product_group_id);

CREATE INDEX ix_product_group_variants_team_id ON public.product_group_variants USING btree (team_id);

CREATE INDEX ix_product_groups_team_id ON public.product_groups USING btree (team_id);

CREATE INDEX ix_proformas_supplier_id ON public.proformas USING btree (supplier_id);

CREATE INDEX ix_proformas_team_id ON public.proformas USING btree (team_id);

CREATE INDEX ix_proformas_team_id_is_archived ON public.proformas USING btree (team_id, is_archived);

CREATE INDEX ix_purchase_orders_supplier_id ON public.purchase_orders USING btree (supplier_id);

CREATE INDEX ix_purchase_orders_team_id ON public.purchase_orders USING btree (team_id);

CREATE INDEX ix_quote_lines_quote_id ON public.quote_lines USING btree (quote_id);

CREATE INDEX ix_quote_lines_team_id ON public.quote_lines USING btree (team_id);

CREATE INDEX ix_quotes_created_by_user_id ON public.quotes USING btree (created_by_user_id);

CREATE INDEX ix_quotes_customer_id ON public.quotes USING btree (customer_id);

CREATE INDEX ix_quotes_sales_staff ON public.quotes USING btree (team_id, sales_staff_id);

CREATE INDEX ix_quotes_team_id ON public.quotes USING btree (team_id);

CREATE INDEX ix_record_workspace_batches_team_id ON public.record_workspace_batches USING btree (team_id);

CREATE INDEX ix_repeating_invoice_lines_schedule_id ON public.repeating_invoice_lines USING btree (schedule_id);

CREATE INDEX ix_repeating_invoice_lines_team_id ON public.repeating_invoice_lines USING btree (team_id);

CREATE INDEX ix_repeating_invoices_created_by ON public.repeating_invoices USING btree (created_by);

CREATE INDEX ix_repeating_invoices_customer_id ON public.repeating_invoices USING btree (customer_id);

CREATE INDEX ix_repeating_invoices_team_id ON public.repeating_invoices USING btree (team_id);

CREATE INDEX ix_role_permissions_team_id ON public.role_permissions USING btree (team_id);

CREATE INDEX ix_roles_team_id ON public.roles USING btree (team_id);

CREATE INDEX ix_sales_order_lines_sales_order_id ON public.sales_order_lines USING btree (sales_order_id);

CREATE INDEX ix_sales_order_lines_team_id ON public.sales_order_lines USING btree (team_id);

CREATE INDEX ix_sales_order_payments_sales_order_id ON public.sales_order_payments USING btree (sales_order_id);

CREATE INDEX ix_sales_order_payments_team_id ON public.sales_order_payments USING btree (team_id);

CREATE INDEX ix_sales_orders_created_by_user_id ON public.sales_orders USING btree (created_by_user_id);

CREATE INDEX ix_sales_orders_customer_id ON public.sales_orders USING btree (customer_id);

CREATE INDEX ix_sales_orders_invoice_id ON public.sales_orders USING btree (invoice_id);

CREATE INDEX ix_sales_orders_location_id ON public.sales_orders USING btree (location_id);

CREATE INDEX ix_sales_orders_quote_id ON public.sales_orders USING btree (quote_id);

CREATE INDEX ix_sales_orders_team_id ON public.sales_orders USING btree (team_id);

CREATE INDEX ix_sales_staff_team_id ON public.sales_staff USING btree (team_id);

CREATE INDEX ix_sku_bom_lines_parent_sku_id ON public.sku_bom_lines USING btree (parent_sku_id);

CREATE INDEX ix_sku_bom_lines_team_id ON public.sku_bom_lines USING btree (team_id);

CREATE UNIQUE INDEX ix_sku_categories_sub_name_active_lower ON public.sku_categories USING btree (team_id, parent_id, lower((name)::text)) WHERE ((parent_id IS NOT NULL) AND (NOT is_archived));

CREATE INDEX ix_sku_categories_team_id ON public.sku_categories USING btree (team_id);

CREATE UNIQUE INDEX ix_sku_categories_top_name_active_lower ON public.sku_categories USING btree (team_id, lower((name)::text)) WHERE ((parent_id IS NULL) AND (NOT is_archived));

CREATE INDEX ix_sku_materials_material ON public.sku_materials USING btree (team_id, material_id);

CREATE INDEX ix_sku_materials_team_id ON public.sku_materials USING btree (team_id);

CREATE INDEX ix_sku_stock_sku_lookup ON public.sku_stock USING btree (sku_id);

CREATE INDEX ix_sku_stock_team_id ON public.sku_stock USING btree (team_id);

CREATE INDEX ix_sku_supplier_prices_team_id ON public.sku_supplier_prices USING btree (team_id);

CREATE INDEX ix_skus_category ON public.skus USING btree (team_id, category_id);

CREATE UNIQUE INDEX ix_skus_design_fabric_lower ON public.skus USING btree (team_id, lower((design)::text), lower((fabric)::text));

CREATE INDEX ix_skus_main_material ON public.skus USING btree (team_id, main_material_id);

CREATE INDEX ix_skus_subcategory ON public.skus USING btree (team_id, subcategory_id);

CREATE INDEX ix_skus_team_id ON public.skus USING btree (team_id);

CREATE INDEX ix_skus_team_id_is_archived ON public.skus USING btree (team_id, is_archived);

CREATE INDEX ix_stock_adjustment_lines_adjustment_id ON public.stock_adjustment_lines USING btree (adjustment_id);

CREATE INDEX ix_stock_adjustment_lines_team_id ON public.stock_adjustment_lines USING btree (team_id);

CREATE INDEX ix_stock_adjustments_created_by_user_id ON public.stock_adjustments USING btree (created_by_user_id);

CREATE INDEX ix_stock_adjustments_location_id ON public.stock_adjustments USING btree (location_id);

CREATE INDEX ix_stock_adjustments_team_id ON public.stock_adjustments USING btree (team_id);

CREATE INDEX ix_stock_reservation_changes_team_id ON public.stock_reservation_changes USING btree (team_id);

CREATE INDEX ix_stock_reservations_holder ON public.stock_reservations USING btree (team_id, holder_kind, holder_id);

CREATE INDEX ix_stock_reservations_sku ON public.stock_reservations USING btree (team_id, sku_id);

CREATE INDEX ix_stock_reservations_team_id ON public.stock_reservations USING btree (team_id);

CREATE INDEX ix_stock_return_lines_return_id ON public.stock_return_lines USING btree (return_id);

CREATE INDEX ix_stock_return_lines_team_id ON public.stock_return_lines USING btree (team_id);

CREATE INDEX ix_stock_returns_created_by_user_id ON public.stock_returns USING btree (created_by_user_id);

CREATE INDEX ix_stock_returns_credit_note_id ON public.stock_returns USING btree (credit_note_id);

CREATE INDEX ix_stock_returns_invoice_id ON public.stock_returns USING btree (invoice_id);

CREATE INDEX ix_stock_returns_location_id ON public.stock_returns USING btree (location_id);

CREATE INDEX ix_stock_returns_team_id ON public.stock_returns USING btree (team_id);

CREATE INDEX ix_stocktake_lines_team_id ON public.stocktake_lines USING btree (team_id);

CREATE INDEX ix_stocktakes_created_by_user_id ON public.stocktakes USING btree (created_by_user_id);

CREATE INDEX ix_stocktakes_location_id ON public.stocktakes USING btree (location_id);

CREATE INDEX ix_stocktakes_team_id ON public.stocktakes USING btree (team_id);

CREATE INDEX ix_storefront_stock_request_reports_team_id ON public.storefront_stock_request_reports USING btree (team_id);

CREATE INDEX ix_supplier_addresses_supplier_id ON public.supplier_addresses USING btree (supplier_id);

CREATE INDEX ix_supplier_addresses_team_id ON public.supplier_addresses USING btree (team_id);

CREATE INDEX ix_supplier_contacts_supplier_id ON public.supplier_contacts USING btree (supplier_id);

CREATE INDEX ix_supplier_contacts_team_id ON public.supplier_contacts USING btree (team_id);

CREATE UNIQUE INDEX ix_suppliers_name_lower ON public.suppliers USING btree (team_id, lower((name)::text));

CREATE INDEX ix_suppliers_team_id ON public.suppliers USING btree (team_id);

CREATE INDEX ix_suppliers_team_id_is_archived ON public.suppliers USING btree (team_id, is_archived);

CREATE INDEX ix_suppliers_vat_number ON public.suppliers USING btree (vat_number);

CREATE INDEX ix_tax_invoices_customer_id ON public.tax_invoices USING btree (customer_id);

CREATE INDEX ix_tax_invoices_sales_staff ON public.tax_invoices USING btree (team_id, sales_staff_id);

CREATE INDEX ix_tax_invoices_team_id ON public.tax_invoices USING btree (team_id);

CREATE INDEX ix_tax_invoices_team_issue_date ON public.tax_invoices USING btree (team_id, issue_date);

CREATE INDEX ix_tax_rules_team_id ON public.tax_rules USING btree (team_id);

CREATE INDEX ix_tenant_invitations_team_id ON public.tenant_invitations USING btree (team_id);

CREATE INDEX ix_tenant_provisioning_attempts_clerk_user_id ON public.tenant_provisioning_attempts USING btree (clerk_user_id);

CREATE INDEX ix_till_baskets_team_id ON public.till_baskets USING btree (team_id);

CREATE INDEX ix_transfer_lines_team_id ON public.transfer_lines USING btree (team_id);

CREATE INDEX ix_transfer_lines_transfer_id ON public.transfer_lines USING btree (transfer_id);

CREATE INDEX ix_transfers_created_by_user_id ON public.transfers USING btree (created_by_user_id);

CREATE INDEX ix_transfers_from_location_id ON public.transfers USING btree (from_location_id);

CREATE INDEX ix_transfers_pick_id ON public.transfers USING btree (pick_id);

CREATE INDEX ix_transfers_status ON public.transfers USING btree (status);

CREATE INDEX ix_transfers_team_id ON public.transfers USING btree (team_id);

CREATE INDEX ix_transfers_to_location_id ON public.transfers USING btree (to_location_id);

CREATE INDEX ix_unit_cost_audit_sku_id ON public.unit_cost_audit USING btree (sku_id);

CREATE INDEX ix_unit_cost_audit_team_id ON public.unit_cost_audit USING btree (team_id);

CREATE INDEX ix_users_default_location_id ON public.users USING btree (default_location_id);

CREATE INDEX ix_users_team_id ON public.users USING btree (team_id);

CREATE INDEX ix_vat201_period_events_actor_user_id ON public.vat201_period_events USING btree (actor_user_id);

CREATE INDEX ix_vat201_period_events_period_id ON public.vat201_period_events USING btree (period_id);

CREATE INDEX ix_vat201_period_events_team_id ON public.vat201_period_events USING btree (team_id);

CREATE INDEX ix_vat201_periods_locked_by_user_id ON public.vat201_periods USING btree (locked_by_user_id);

CREATE INDEX ix_vat201_periods_team_id ON public.vat201_periods USING btree (team_id);

CREATE UNIQUE INDEX uq_bills_supplier_ref_ci ON public.bills USING btree (team_id, supplier_id, lower((supplier_ref)::text)) WHERE ((btrim((supplier_ref)::text) <> ''::text) AND (NOT is_archive) AND (NOT ((archived_at IS NOT NULL) AND ((approval_status)::text <> 'approved'::text))));

CREATE UNIQUE INDEX uq_cin7_import_runs_one_active ON public.cin7_import_runs USING btree (team_id, active_lock);

CREATE UNIQUE INDEX uq_deliveries_invoice_active ON public.deliveries USING btree (team_id, invoice_id) WHERE ((invoice_id IS NOT NULL) AND ((status)::text <> 'cancelled'::text));

CREATE UNIQUE INDEX uq_deliveries_layby_active ON public.deliveries USING btree (team_id, layby_id) WHERE ((layby_id IS NOT NULL) AND ((status)::text <> 'cancelled'::text));

CREATE UNIQUE INDEX uq_deliveries_sales_order_active ON public.deliveries USING btree (team_id, sales_order_id) WHERE ((sales_order_id IS NOT NULL) AND ((status)::text <> 'cancelled'::text));

CREATE UNIQUE INDEX uq_location_bins_location_code_active ON public.location_bins USING btree (team_id, location_id, lower((code)::text)) WHERE (NOT is_archived);

CREATE UNIQUE INDEX uq_location_bins_location_slot_active ON public.location_bins USING btree (team_id, location_id, row_code, bay, level) WHERE (NOT is_archived);

CREATE UNIQUE INDEX uq_location_bins_one_active_default ON public.location_bins USING btree (team_id, location_id) WHERE (is_default AND (NOT is_archived));

CREATE UNIQUE INDEX uq_memberships_legacy_home ON public.memberships USING btree (user_id) WHERE is_legacy_home;

CREATE UNIQUE INDEX uq_pending_tenant_invitation_email ON public.tenant_invitations USING btree (team_id, email) WHERE ((status)::text = 'pending'::text);

CREATE UNIQUE INDEX uq_picks_sales_order_line_active ON public.picks USING btree (team_id, sales_order_line_id) WHERE ((sales_order_line_id IS NOT NULL) AND ((status)::text <> 'cancelled'::text));

CREATE UNIQUE INDEX uq_po_lines_po_sku ON public.po_lines USING btree (team_id, po_id, sku_id) WHERE (sku_id IS NOT NULL);

CREATE UNIQUE INDEX uq_stocktakes_location_in_progress ON public.stocktakes USING btree (team_id, location_id) WHERE ((status)::text = 'in_progress'::text);

CREATE TRIGGER firstout_invitation_approval_guard BEFORE INSERT OR UPDATE OF status ON public.tenant_invitations FOR EACH ROW EXECUTE FUNCTION public.firstout_guard_invitation_approval();

CREATE TRIGGER firstout_kit_rollback_guard BEFORE INSERT ON public.deliveries FOR EACH ROW EXECUTE FUNCTION public.firstout_guard_kit_rollback();

CREATE TRIGGER firstout_kit_rollback_guard BEFORE UPDATE OF status, invoice_id ON public.laybys FOR EACH ROW EXECUTE FUNCTION public.firstout_guard_kit_rollback();

CREATE TRIGGER firstout_kit_rollback_guard BEFORE INSERT OR UPDATE OF status, staging_location_id, invoice_id ON public.picks FOR EACH ROW EXECUTE FUNCTION public.firstout_guard_kit_rollback();

CREATE TRIGGER firstout_kit_rollback_guard BEFORE UPDATE OF held_qty, hold_location_id, hold_unit_cost_zar ON public.sales_order_lines FOR EACH ROW EXECUTE FUNCTION public.firstout_guard_kit_rollback();

CREATE TRIGGER firstout_kit_rollback_guard BEFORE UPDATE OF status, invoice_id, hold_stock, location_id ON public.sales_orders FOR EACH ROW EXECUTE FUNCTION public.firstout_guard_kit_rollback();

CREATE TRIGGER firstout_kit_rollback_guard BEFORE INSERT OR UPDATE OF invoice_line_id, return_id ON public.stock_return_lines FOR EACH ROW EXECUTE FUNCTION public.firstout_guard_kit_rollback();

CREATE TRIGGER firstout_kit_rollback_guard BEFORE UPDATE OF status, disposition ON public.stock_returns FOR EACH ROW EXECUTE FUNCTION public.firstout_guard_kit_rollback();

CREATE TRIGGER firstout_kit_rollback_guard BEFORE INSERT OR UPDATE OF status, pick_id ON public.transfers FOR EACH ROW EXECUTE FUNCTION public.firstout_guard_kit_rollback();

CREATE TRIGGER stock_reservations_mark_change AFTER INSERT OR DELETE OR UPDATE ON public.stock_reservations FOR EACH ROW EXECUTE FUNCTION public.mark_stock_reservation_change();

ALTER TABLE ONLY public.archive_credit_note_lines
    ADD CONSTRAINT archive_credit_note_lines_credit_note_id_fkey FOREIGN KEY (credit_note_id) REFERENCES public.archive_credit_notes(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.archive_credit_note_lines
    ADD CONSTRAINT archive_credit_note_lines_sku_id_fkey FOREIGN KEY (sku_id) REFERENCES public.skus(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.archive_credit_notes
    ADD CONSTRAINT archive_credit_notes_customer_id_fkey FOREIGN KEY (customer_id) REFERENCES public.customers(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.bank_import_line_allocations
    ADD CONSTRAINT bank_import_line_allocations_line_id_fkey FOREIGN KEY (line_id) REFERENCES public.bank_import_lines(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.bank_import_line_allocations
    ADD CONSTRAINT bank_import_line_allocations_payment_id_fkey FOREIGN KEY (payment_id) REFERENCES public.payments(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.bill_attachments
    ADD CONSTRAINT bill_attachments_team_id_fkey FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.bill_attachments
    ADD CONSTRAINT bill_attachments_uploaded_by_id_fkey FOREIGN KEY (uploaded_by_id) REFERENCES public.users(id) ON DELETE SET NULL;

ALTER TABLE ONLY public.books_period_events
    ADD CONSTRAINT books_period_events_actor_user_id_fkey FOREIGN KEY (actor_user_id) REFERENCES public.users(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.books_period_events
    ADD CONSTRAINT books_period_events_team_id_fkey FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.cin7_import_runs
    ADD CONSTRAINT cin7_import_runs_dry_run_id_fkey FOREIGN KEY (dry_run_id) REFERENCES public.cin7_import_runs(id) ON DELETE SET NULL;

ALTER TABLE ONLY public.cin7_import_runs
    ADD CONSTRAINT cin7_import_runs_user_id_fkey FOREIGN KEY (user_id) REFERENCES public.users(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.comms_messages
    ADD CONSTRAINT comms_messages_actor_user_id_fkey FOREIGN KEY (actor_user_id) REFERENCES public.users(id) ON DELETE SET NULL;

ALTER TABLE ONLY public.customer_addresses
    ADD CONSTRAINT customer_addresses_customer_id_fkey FOREIGN KEY (customer_id) REFERENCES public.customers(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.customer_contacts
    ADD CONSTRAINT customer_contacts_customer_id_fkey FOREIGN KEY (customer_id) REFERENCES public.customers(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.customer_portal_users
    ADD CONSTRAINT customer_portal_users_customer_id_fkey FOREIGN KEY (customer_id) REFERENCES public.customers(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.accounts
    ADD CONSTRAINT fk_accounts_team FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.archive_credit_note_lines
    ADD CONSTRAINT fk_archive_credit_note_lines_team FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.archive_credit_notes
    ADD CONSTRAINT fk_archive_credit_notes_team FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.bank_import_line_allocations
    ADD CONSTRAINT fk_bank_import_line_allocations_team FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.bank_import_lines
    ADD CONSTRAINT fk_bank_import_lines_import_id_bank_imports FOREIGN KEY (import_id) REFERENCES public.bank_imports(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.bank_import_lines
    ADD CONSTRAINT fk_bank_import_lines_matched_journal_id_journal_entries FOREIGN KEY (matched_journal_id) REFERENCES public.journal_entries(id) ON DELETE SET NULL;

ALTER TABLE ONLY public.bank_import_lines
    ADD CONSTRAINT fk_bank_import_lines_matched_payment_id_payments FOREIGN KEY (matched_payment_id) REFERENCES public.payments(id) ON DELETE SET NULL;

ALTER TABLE ONLY public.bank_import_lines
    ADD CONSTRAINT fk_bank_import_lines_team FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.bank_imports
    ADD CONSTRAINT fk_bank_imports_account_id_accounts FOREIGN KEY (account_id) REFERENCES public.accounts(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.bank_imports
    ADD CONSTRAINT fk_bank_imports_team FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.bank_rules
    ADD CONSTRAINT fk_bank_rules_bank_account_id_accounts FOREIGN KEY (bank_account_id) REFERENCES public.accounts(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.bank_rules
    ADD CONSTRAINT fk_bank_rules_target_account_id_accounts FOREIGN KEY (target_account_id) REFERENCES public.accounts(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.bank_rules
    ADD CONSTRAINT fk_bank_rules_team FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.bill_attachments
    ADD CONSTRAINT fk_bill_attachments_bill_tenant FOREIGN KEY (team_id, bill_id) REFERENCES public.bills(team_id, id) ON DELETE CASCADE;

ALTER TABLE ONLY public.bill_lines
    ADD CONSTRAINT fk_bill_lines_bill_id_bills FOREIGN KEY (bill_id) REFERENCES public.bills(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.bill_lines
    ADD CONSTRAINT fk_bill_lines_team FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.bills
    ADD CONSTRAINT fk_bills_archived_by_id_users FOREIGN KEY (archived_by_id) REFERENCES public.users(id) ON DELETE SET NULL;

ALTER TABLE ONLY public.bills
    ADD CONSTRAINT fk_bills_purchase_order_id FOREIGN KEY (purchase_order_id) REFERENCES public.purchase_orders(id) ON DELETE SET NULL;

ALTER TABLE ONLY public.bills
    ADD CONSTRAINT fk_bills_supplier_id_suppliers FOREIGN KEY (supplier_id) REFERENCES public.suppliers(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.bills
    ADD CONSTRAINT fk_bills_team FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.bills
    ADD CONSTRAINT fk_bills_voided_by_id_users FOREIGN KEY (voided_by_id) REFERENCES public.users(id) ON DELETE SET NULL;

ALTER TABLE ONLY public.bin_stock
    ADD CONSTRAINT fk_bin_stock_bin_id_location_bins FOREIGN KEY (bin_id) REFERENCES public.location_bins(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.bin_stock
    ADD CONSTRAINT fk_bin_stock_sku_id_skus FOREIGN KEY (sku_id) REFERENCES public.skus(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.bin_stock
    ADD CONSTRAINT fk_bin_stock_team FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.books_events
    ADD CONSTRAINT fk_books_events_actor_user_id_users FOREIGN KEY (actor_user_id) REFERENCES public.users(id) ON DELETE SET NULL;

ALTER TABLE ONLY public.books_events
    ADD CONSTRAINT fk_books_events_team FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.books_period_events
    ADD CONSTRAINT fk_books_period_events_period_tenant FOREIGN KEY (team_id, period_id) REFERENCES public.books_periods(team_id, id) ON DELETE CASCADE;

ALTER TABLE ONLY public.books_periods
    ADD CONSTRAINT fk_books_periods_locked_by_user_id_users FOREIGN KEY (locked_by_user_id) REFERENCES public.users(id) ON DELETE SET NULL;

ALTER TABLE ONLY public.books_periods
    ADD CONSTRAINT fk_books_periods_team FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.category_account_maps
    ADD CONSTRAINT fk_category_account_maps_team FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.cin7_import_runs
    ADD CONSTRAINT fk_cin7_import_runs_team FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.comms_messages
    ADD CONSTRAINT fk_comms_messages_team FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.credit_notes
    ADD CONSTRAINT fk_credit_notes_invoice_id_tax_invoices FOREIGN KEY (invoice_id) REFERENCES public.tax_invoices(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.credit_notes
    ADD CONSTRAINT fk_credit_notes_team FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.customer_addresses
    ADD CONSTRAINT fk_customer_addresses_team FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.customer_contacts
    ADD CONSTRAINT fk_customer_contacts_team FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.customer_portal_users
    ADD CONSTRAINT fk_customer_portal_users_team FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.customers
    ADD CONSTRAINT fk_customers_price_list_id FOREIGN KEY (price_list_id) REFERENCES public.price_lists(id) ON DELETE SET NULL;

ALTER TABLE ONLY public.customers
    ADD CONSTRAINT fk_customers_team FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.deliveries
    ADD CONSTRAINT fk_deliveries_created_by_user_id_users FOREIGN KEY (created_by_user_id) REFERENCES public.users(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.deliveries
    ADD CONSTRAINT fk_deliveries_invoice_id_tax_invoices FOREIGN KEY (invoice_id) REFERENCES public.tax_invoices(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.deliveries
    ADD CONSTRAINT fk_deliveries_layby_id_laybys FOREIGN KEY (layby_id) REFERENCES public.laybys(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.deliveries
    ADD CONSTRAINT fk_deliveries_location_id_locations FOREIGN KEY (location_id) REFERENCES public.locations(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.deliveries
    ADD CONSTRAINT fk_deliveries_sales_order_id FOREIGN KEY (sales_order_id) REFERENCES public.sales_orders(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.deliveries
    ADD CONSTRAINT fk_deliveries_team FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.delivery_lines
    ADD CONSTRAINT fk_delivery_lines_delivery_id_deliveries FOREIGN KEY (delivery_id) REFERENCES public.deliveries(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.delivery_lines
    ADD CONSTRAINT fk_delivery_lines_sku_id_skus FOREIGN KEY (sku_id) REFERENCES public.skus(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.delivery_lines
    ADD CONSTRAINT fk_delivery_lines_team FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.document_sequences
    ADD CONSTRAINT fk_document_sequences_team_id_teams FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.held_sale_operations
    ADD CONSTRAINT fk_held_sale_operations_showroom_tenant FOREIGN KEY (team_id, location_id) REFERENCES public.locations(team_id, id) ON DELETE CASCADE;

ALTER TABLE ONLY public.held_sales
    ADD CONSTRAINT fk_held_sales_showroom_tenant FOREIGN KEY (team_id, location_id) REFERENCES public.locations(team_id, id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.home_layouts
    ADD CONSTRAINT fk_home_layouts_membership FOREIGN KEY (user_id, team_id) REFERENCES public.memberships(user_id, team_id) ON DELETE CASCADE;

ALTER TABLE ONLY public.invoice_lines
    ADD CONSTRAINT fk_invoice_lines_invoice_id_tax_invoices FOREIGN KEY (invoice_id) REFERENCES public.tax_invoices(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.invoice_lines
    ADD CONSTRAINT fk_invoice_lines_sku_id_skus FOREIGN KEY (sku_id) REFERENCES public.skus(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.invoice_lines
    ADD CONSTRAINT fk_invoice_lines_team FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.journal_entries
    ADD CONSTRAINT fk_journal_entries_team FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.journal_entries
    ADD CONSTRAINT fk_journal_entries_voided_by_id_journal_entries FOREIGN KEY (voided_by_id) REFERENCES public.journal_entries(id) ON DELETE SET NULL;

ALTER TABLE ONLY public.journal_lines
    ADD CONSTRAINT fk_journal_lines_account_id_accounts FOREIGN KEY (account_id) REFERENCES public.accounts(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.journal_lines
    ADD CONSTRAINT fk_journal_lines_entry_id_journal_entries FOREIGN KEY (entry_id) REFERENCES public.journal_entries(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.journal_lines
    ADD CONSTRAINT fk_journal_lines_team FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.landing_bills
    ADD CONSTRAINT fk_landing_bills_po_id_purchase_orders FOREIGN KEY (po_id) REFERENCES public.purchase_orders(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.landing_bills
    ADD CONSTRAINT fk_landing_bills_team FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.layby_lines
    ADD CONSTRAINT fk_layby_lines_layby_id_laybys FOREIGN KEY (layby_id) REFERENCES public.laybys(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.layby_lines
    ADD CONSTRAINT fk_layby_lines_sku_id_skus FOREIGN KEY (sku_id) REFERENCES public.skus(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.layby_lines
    ADD CONSTRAINT fk_layby_lines_team FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.layby_payments
    ADD CONSTRAINT fk_layby_payments_layby_id_laybys FOREIGN KEY (layby_id) REFERENCES public.laybys(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.layby_payments
    ADD CONSTRAINT fk_layby_payments_team FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.laybys
    ADD CONSTRAINT fk_laybys_created_by_user_id_users FOREIGN KEY (created_by_user_id) REFERENCES public.users(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.laybys
    ADD CONSTRAINT fk_laybys_customer_id_customers FOREIGN KEY (customer_id) REFERENCES public.customers(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.laybys
    ADD CONSTRAINT fk_laybys_invoice_id_tax_invoices FOREIGN KEY (invoice_id) REFERENCES public.tax_invoices(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.laybys
    ADD CONSTRAINT fk_laybys_location_id_locations FOREIGN KEY (location_id) REFERENCES public.locations(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.laybys
    ADD CONSTRAINT fk_laybys_team FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.location_bins
    ADD CONSTRAINT fk_location_bins_location_id_locations FOREIGN KEY (location_id) REFERENCES public.locations(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.location_bins
    ADD CONSTRAINT fk_location_bins_team FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.location_stock
    ADD CONSTRAINT fk_location_stock_location_id_locations FOREIGN KEY (location_id) REFERENCES public.locations(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.location_stock
    ADD CONSTRAINT fk_location_stock_sku_id_skus FOREIGN KEY (sku_id) REFERENCES public.skus(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.location_stock
    ADD CONSTRAINT fk_location_stock_team FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.locations
    ADD CONSTRAINT fk_locations_team FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.mcp_action_activity
    ADD CONSTRAINT fk_mcp_action_activity_owner FOREIGN KEY (team_id, user_id, token_id) REFERENCES public.mcp_tokens(team_id, user_id, id) ON DELETE CASCADE;

ALTER TABLE ONLY public.mcp_operations
    ADD CONSTRAINT fk_mcp_operations_owner FOREIGN KEY (team_id, user_id, token_id) REFERENCES public.mcp_tokens(team_id, user_id, id) ON DELETE CASCADE;

ALTER TABLE ONLY public.mcp_token_activity
    ADD CONSTRAINT fk_mcp_token_activity_owner FOREIGN KEY (team_id, user_id, token_id) REFERENCES public.mcp_tokens(team_id, user_id, id) ON DELETE CASCADE;

ALTER TABLE ONLY public.mcp_tokens
    ADD CONSTRAINT fk_mcp_tokens_membership FOREIGN KEY (user_id, team_id) REFERENCES public.memberships(user_id, team_id) ON DELETE CASCADE;

ALTER TABLE ONLY public.ops_commerce_acknowledgements
    ADD CONSTRAINT fk_ops_commerce_acknowledgements_team FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.ops_commerce_fulfillment_events
    ADD CONSTRAINT fk_ops_commerce_fulfillment_events_team FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.ops_commerce_orders
    ADD CONSTRAINT fk_ops_commerce_orders_team FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.ops_commerce_refund_events
    ADD CONSTRAINT fk_ops_commerce_refund_events_team FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.ops_commerce_refunds
    ADD CONSTRAINT fk_ops_commerce_refunds_team FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.password_reset_tokens
    ADD CONSTRAINT fk_password_reset_tokens_user_id_users FOREIGN KEY (user_id) REFERENCES public.users(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.payment_allocations
    ADD CONSTRAINT fk_payment_allocations_bill_tenant FOREIGN KEY (team_id, bill_id) REFERENCES public.bills(team_id, id);

ALTER TABLE ONLY public.payment_allocations
    ADD CONSTRAINT fk_payment_allocations_invoice_tenant FOREIGN KEY (team_id, invoice_id) REFERENCES public.tax_invoices(team_id, id);

ALTER TABLE ONLY public.payment_allocations
    ADD CONSTRAINT fk_payment_allocations_payment_tenant FOREIGN KEY (team_id, payment_id) REFERENCES public.payments(team_id, id);

ALTER TABLE ONLY public.payment_reminder_sends
    ADD CONSTRAINT fk_payment_reminder_sends_team FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.payment_terms
    ADD CONSTRAINT fk_payment_terms_team FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.payments
    ADD CONSTRAINT fk_payments_bill_id_bills FOREIGN KEY (bill_id) REFERENCES public.bills(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.payments
    ADD CONSTRAINT fk_payments_customer_tenant FOREIGN KEY (team_id, customer_id) REFERENCES public.customers(team_id, id);

ALTER TABLE ONLY public.payments
    ADD CONSTRAINT fk_payments_invoice_id_tax_invoices FOREIGN KEY (invoice_id) REFERENCES public.tax_invoices(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.payments
    ADD CONSTRAINT fk_payments_supplier_tenant FOREIGN KEY (team_id, supplier_id) REFERENCES public.suppliers(team_id, id);

ALTER TABLE ONLY public.payments
    ADD CONSTRAINT fk_payments_team FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.payments
    ADD CONSTRAINT fk_payments_voided_by_id_users FOREIGN KEY (voided_by_id) REFERENCES public.users(id) ON DELETE SET NULL;

ALTER TABLE ONLY public.pick_allocations
    ADD CONSTRAINT fk_pick_allocations_location_id_locations FOREIGN KEY (location_id) REFERENCES public.locations(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.pick_allocations
    ADD CONSTRAINT fk_pick_allocations_pick_line_id_pick_lines FOREIGN KEY (pick_line_id) REFERENCES public.pick_lines(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.pick_allocations
    ADD CONSTRAINT fk_pick_allocations_team FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.pick_lines
    ADD CONSTRAINT fk_pick_lines_pick_id_picks FOREIGN KEY (pick_id) REFERENCES public.picks(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.pick_lines
    ADD CONSTRAINT fk_pick_lines_sku_id_skus FOREIGN KEY (sku_id) REFERENCES public.skus(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.pick_lines
    ADD CONSTRAINT fk_pick_lines_team FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.picks
    ADD CONSTRAINT fk_picks_customer_id_customers FOREIGN KEY (customer_id) REFERENCES public.customers(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.picks
    ADD CONSTRAINT fk_picks_invoice_id_tax_invoices FOREIGN KEY (invoice_id) REFERENCES public.tax_invoices(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.picks
    ADD CONSTRAINT fk_picks_kit_sku_id_skus FOREIGN KEY (kit_sku_id) REFERENCES public.skus(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.picks
    ADD CONSTRAINT fk_picks_sales_order_line_id FOREIGN KEY (sales_order_line_id) REFERENCES public.sales_order_lines(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.picks
    ADD CONSTRAINT fk_picks_staging_location_id_locations FOREIGN KEY (staging_location_id) REFERENCES public.locations(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.picks
    ADD CONSTRAINT fk_picks_team FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.po_lines
    ADD CONSTRAINT fk_po_lines_po_id_purchase_orders FOREIGN KEY (po_id) REFERENCES public.purchase_orders(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.po_lines
    ADD CONSTRAINT fk_po_lines_sku_id_skus FOREIGN KEY (sku_id) REFERENCES public.skus(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.po_lines
    ADD CONSTRAINT fk_po_lines_team FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.portal_access
    ADD CONSTRAINT fk_portal_access_customer_scope FOREIGN KEY (organisation_id, customer_id) REFERENCES public.customers(team_id, id);

ALTER TABLE ONLY public.portal_access
    ADD CONSTRAINT fk_portal_access_user_scope FOREIGN KEY (organisation_id, portal_user_id) REFERENCES public.customer_portal_users(team_id, id);

ALTER TABLE ONLY public.portal_invitations
    ADD CONSTRAINT fk_portal_invitation_customer_scope FOREIGN KEY (organisation_id, customer_id) REFERENCES public.customers(team_id, id);

ALTER TABLE ONLY public.price_list_items
    ADD CONSTRAINT fk_price_list_items_team FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.price_lists
    ADD CONSTRAINT fk_price_lists_team FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.product_group_variants
    ADD CONSTRAINT fk_product_group_variants_team FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.product_groups
    ADD CONSTRAINT fk_product_groups_team FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.proformas
    ADD CONSTRAINT fk_proformas_supplier_id_suppliers FOREIGN KEY (supplier_id) REFERENCES public.suppliers(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.proformas
    ADD CONSTRAINT fk_proformas_team FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.purchase_orders
    ADD CONSTRAINT fk_purchase_orders_proforma_id_proformas FOREIGN KEY (proforma_id) REFERENCES public.proformas(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.purchase_orders
    ADD CONSTRAINT fk_purchase_orders_received_location_id_locations FOREIGN KEY (received_location_id) REFERENCES public.locations(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.purchase_orders
    ADD CONSTRAINT fk_purchase_orders_supplier_id_suppliers FOREIGN KEY (supplier_id) REFERENCES public.suppliers(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.purchase_orders
    ADD CONSTRAINT fk_purchase_orders_team FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.quote_lines
    ADD CONSTRAINT fk_quote_lines_team FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.quotes
    ADD CONSTRAINT fk_quotes_converted_invoice_tenant FOREIGN KEY (team_id, converted_invoice_id) REFERENCES public.tax_invoices(team_id, id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.quotes
    ADD CONSTRAINT fk_quotes_sales_staff_tenant FOREIGN KEY (team_id, sales_staff_id) REFERENCES public.sales_staff(team_id, id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.quotes
    ADD CONSTRAINT fk_quotes_team FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.repeating_invoice_lines
    ADD CONSTRAINT fk_repeating_invoice_lines_schedule_id_repeating_invoices FOREIGN KEY (schedule_id) REFERENCES public.repeating_invoices(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.repeating_invoice_lines
    ADD CONSTRAINT fk_repeating_invoice_lines_team FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.repeating_invoices
    ADD CONSTRAINT fk_repeating_invoices_created_by_users FOREIGN KEY (created_by) REFERENCES public.users(id) ON DELETE SET NULL;

ALTER TABLE ONLY public.repeating_invoices
    ADD CONSTRAINT fk_repeating_invoices_customer_id_customers FOREIGN KEY (customer_id) REFERENCES public.customers(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.repeating_invoices
    ADD CONSTRAINT fk_repeating_invoices_team FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.role_permissions
    ADD CONSTRAINT fk_role_permissions_role_id_roles FOREIGN KEY (role_id) REFERENCES public.roles(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.role_permissions
    ADD CONSTRAINT fk_role_permissions_team FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.roles
    ADD CONSTRAINT fk_roles_team FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.sales_order_lines
    ADD CONSTRAINT fk_sales_order_lines_team FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.sales_order_payments
    ADD CONSTRAINT fk_sales_order_payments_team FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.sales_orders
    ADD CONSTRAINT fk_sales_orders_team FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.sku_bom_lines
    ADD CONSTRAINT fk_sku_bom_lines_component_sku_id_skus FOREIGN KEY (component_sku_id) REFERENCES public.skus(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.sku_bom_lines
    ADD CONSTRAINT fk_sku_bom_lines_parent_sku_id_skus FOREIGN KEY (parent_sku_id) REFERENCES public.skus(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.sku_bom_lines
    ADD CONSTRAINT fk_sku_bom_lines_team FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.sku_categories
    ADD CONSTRAINT fk_sku_categories_parent_tenant FOREIGN KEY (team_id, parent_id) REFERENCES public.sku_categories(team_id, id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.sku_materials
    ADD CONSTRAINT fk_sku_materials_material_tenant FOREIGN KEY (team_id, material_id) REFERENCES public.materials(team_id, id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.sku_materials
    ADD CONSTRAINT fk_sku_materials_sku_tenant FOREIGN KEY (team_id, sku_id) REFERENCES public.skus(team_id, id) ON DELETE CASCADE;

ALTER TABLE ONLY public.sku_stock
    ADD CONSTRAINT fk_sku_stock_sku_id_skus FOREIGN KEY (sku_id) REFERENCES public.skus(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.sku_stock
    ADD CONSTRAINT fk_sku_stock_team FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.sku_supplier_prices
    ADD CONSTRAINT fk_sku_supplier_prices_team FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.skus
    ADD CONSTRAINT fk_skus_archived_by_id_users FOREIGN KEY (archived_by_id) REFERENCES public.users(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.skus
    ADD CONSTRAINT fk_skus_category_tenant FOREIGN KEY (team_id, category_id) REFERENCES public.sku_categories(team_id, id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.skus
    ADD CONSTRAINT fk_skus_main_material_tenant FOREIGN KEY (team_id, main_material_id) REFERENCES public.materials(team_id, id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.skus
    ADD CONSTRAINT fk_skus_preferred_supplier_id_suppliers FOREIGN KEY (preferred_supplier_id) REFERENCES public.suppliers(id) ON DELETE SET NULL;

ALTER TABLE ONLY public.skus
    ADD CONSTRAINT fk_skus_subcategory_tenant FOREIGN KEY (team_id, subcategory_id, category_id) REFERENCES public.sku_categories(team_id, id, parent_id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.skus
    ADD CONSTRAINT fk_skus_team FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.stock_adjustment_lines
    ADD CONSTRAINT fk_stock_adjustment_lines_adjustment_id_stock_adjustments FOREIGN KEY (adjustment_id) REFERENCES public.stock_adjustments(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.stock_adjustment_lines
    ADD CONSTRAINT fk_stock_adjustment_lines_sku_id_skus FOREIGN KEY (sku_id) REFERENCES public.skus(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.stock_adjustment_lines
    ADD CONSTRAINT fk_stock_adjustment_lines_team FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.stock_adjustments
    ADD CONSTRAINT fk_stock_adjustments_created_by_user_id_users FOREIGN KEY (created_by_user_id) REFERENCES public.users(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.stock_adjustments
    ADD CONSTRAINT fk_stock_adjustments_location_id_locations FOREIGN KEY (location_id) REFERENCES public.locations(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.stock_adjustments
    ADD CONSTRAINT fk_stock_adjustments_team FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.stock_reservations
    ADD CONSTRAINT fk_stock_reservations_showroom_tenant FOREIGN KEY (team_id, location_id) REFERENCES public.locations(team_id, id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.stock_return_lines
    ADD CONSTRAINT fk_stock_return_lines_invoice_line_id_invoice_lines FOREIGN KEY (invoice_line_id) REFERENCES public.invoice_lines(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.stock_return_lines
    ADD CONSTRAINT fk_stock_return_lines_return_id_stock_returns FOREIGN KEY (return_id) REFERENCES public.stock_returns(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.stock_return_lines
    ADD CONSTRAINT fk_stock_return_lines_sku_id_skus FOREIGN KEY (sku_id) REFERENCES public.skus(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.stock_return_lines
    ADD CONSTRAINT fk_stock_return_lines_team FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.stock_returns
    ADD CONSTRAINT fk_stock_returns_created_by_user_id_users FOREIGN KEY (created_by_user_id) REFERENCES public.users(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.stock_returns
    ADD CONSTRAINT fk_stock_returns_credit_note_id_credit_notes FOREIGN KEY (credit_note_id) REFERENCES public.credit_notes(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.stock_returns
    ADD CONSTRAINT fk_stock_returns_invoice_id_tax_invoices FOREIGN KEY (invoice_id) REFERENCES public.tax_invoices(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.stock_returns
    ADD CONSTRAINT fk_stock_returns_location_id_locations FOREIGN KEY (location_id) REFERENCES public.locations(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.stock_returns
    ADD CONSTRAINT fk_stock_returns_team FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.stocktake_lines
    ADD CONSTRAINT fk_stocktake_lines_sku_id_skus FOREIGN KEY (sku_id) REFERENCES public.skus(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.stocktake_lines
    ADD CONSTRAINT fk_stocktake_lines_stocktake_id_stocktakes FOREIGN KEY (stocktake_id) REFERENCES public.stocktakes(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.stocktake_lines
    ADD CONSTRAINT fk_stocktake_lines_team FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.stocktakes
    ADD CONSTRAINT fk_stocktakes_created_by_user_id_users FOREIGN KEY (created_by_user_id) REFERENCES public.users(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.stocktakes
    ADD CONSTRAINT fk_stocktakes_location_id_locations FOREIGN KEY (location_id) REFERENCES public.locations(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.stocktakes
    ADD CONSTRAINT fk_stocktakes_team FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.supplier_addresses
    ADD CONSTRAINT fk_supplier_addresses_team FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.supplier_contacts
    ADD CONSTRAINT fk_supplier_contacts_team FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.suppliers
    ADD CONSTRAINT fk_suppliers_team FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.tax_invoices
    ADD CONSTRAINT fk_tax_invoices_archived_by_id_users FOREIGN KEY (archived_by_id) REFERENCES public.users(id) ON DELETE SET NULL;

ALTER TABLE ONLY public.tax_invoices
    ADD CONSTRAINT fk_tax_invoices_customer_id_customers FOREIGN KEY (customer_id) REFERENCES public.customers(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.tax_invoices
    ADD CONSTRAINT fk_tax_invoices_sales_staff_tenant FOREIGN KEY (team_id, sales_staff_id) REFERENCES public.sales_staff(team_id, id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.tax_invoices
    ADD CONSTRAINT fk_tax_invoices_team FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.tax_rules
    ADD CONSTRAINT fk_tax_rules_team FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.team_settings
    ADD CONSTRAINT fk_team_settings_default_receive_location_id_locations FOREIGN KEY (default_receive_location_id) REFERENCES public.locations(id) ON DELETE SET NULL;

ALTER TABLE ONLY public.team_settings
    ADD CONSTRAINT fk_team_settings_default_till_location_id_locations FOREIGN KEY (default_till_location_id) REFERENCES public.locations(id) ON DELETE SET NULL;

ALTER TABLE ONLY public.till_baskets
    ADD CONSTRAINT fk_till_baskets_showroom_tenant FOREIGN KEY (team_id, location_id) REFERENCES public.locations(team_id, id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.transfer_lines
    ADD CONSTRAINT fk_transfer_lines_from_bin_id_location_bins FOREIGN KEY (from_bin_id) REFERENCES public.location_bins(id) ON DELETE SET NULL;

ALTER TABLE ONLY public.transfer_lines
    ADD CONSTRAINT fk_transfer_lines_sku_id_skus FOREIGN KEY (sku_id) REFERENCES public.skus(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.transfer_lines
    ADD CONSTRAINT fk_transfer_lines_team FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.transfer_lines
    ADD CONSTRAINT fk_transfer_lines_to_bin_id_location_bins FOREIGN KEY (to_bin_id) REFERENCES public.location_bins(id) ON DELETE SET NULL;

ALTER TABLE ONLY public.transfer_lines
    ADD CONSTRAINT fk_transfer_lines_transfer_id_transfers FOREIGN KEY (transfer_id) REFERENCES public.transfers(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.transfers
    ADD CONSTRAINT fk_transfers_created_by_user_id_users FOREIGN KEY (created_by_user_id) REFERENCES public.users(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.transfers
    ADD CONSTRAINT fk_transfers_dispatched_by_user_id_users FOREIGN KEY (dispatched_by_user_id) REFERENCES public.users(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.transfers
    ADD CONSTRAINT fk_transfers_from_location_id_locations FOREIGN KEY (from_location_id) REFERENCES public.locations(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.transfers
    ADD CONSTRAINT fk_transfers_pick_id_picks FOREIGN KEY (pick_id) REFERENCES public.picks(id) ON DELETE SET NULL;

ALTER TABLE ONLY public.transfers
    ADD CONSTRAINT fk_transfers_received_by_user_id_users FOREIGN KEY (received_by_user_id) REFERENCES public.users(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.transfers
    ADD CONSTRAINT fk_transfers_team FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.transfers
    ADD CONSTRAINT fk_transfers_to_location_id_locations FOREIGN KEY (to_location_id) REFERENCES public.locations(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.unit_cost_audit
    ADD CONSTRAINT fk_unit_cost_audit_team FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.users
    ADD CONSTRAINT fk_users_default_location_id_locations FOREIGN KEY (default_location_id) REFERENCES public.locations(id) ON DELETE SET NULL;

ALTER TABLE ONLY public.users
    ADD CONSTRAINT fk_users_team_id_teams FOREIGN KEY (team_id) REFERENCES public.teams(id);

ALTER TABLE ONLY public.vat201_period_events
    ADD CONSTRAINT fk_vat201_period_events_actor_user_id_users FOREIGN KEY (actor_user_id) REFERENCES public.users(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.vat201_period_events
    ADD CONSTRAINT fk_vat201_period_events_period_id_vat201_periods FOREIGN KEY (period_id) REFERENCES public.vat201_periods(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.vat201_period_events
    ADD CONSTRAINT fk_vat201_period_events_team FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.vat201_periods
    ADD CONSTRAINT fk_vat201_periods_locked_by_user_id_users FOREIGN KEY (locked_by_user_id) REFERENCES public.users(id) ON DELETE SET NULL;

ALTER TABLE ONLY public.vat201_periods
    ADD CONSTRAINT fk_vat201_periods_team FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.held_sale_operations
    ADD CONSTRAINT held_sale_operations_team_id_fkey FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.held_sales
    ADD CONSTRAINT held_sales_team_id_fkey FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.home_layouts
    ADD CONSTRAINT home_layouts_team_id_fkey FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.home_layouts
    ADD CONSTRAINT home_layouts_user_id_fkey FOREIGN KEY (user_id) REFERENCES public.users(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.materials
    ADD CONSTRAINT materials_team_id_fkey FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.mcp_action_activity
    ADD CONSTRAINT mcp_action_activity_team_id_fkey FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.mcp_operations
    ADD CONSTRAINT mcp_operations_team_id_fkey FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.mcp_token_activity
    ADD CONSTRAINT mcp_token_activity_team_id_fkey FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.mcp_tokens
    ADD CONSTRAINT mcp_tokens_team_id_fkey FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.memberships
    ADD CONSTRAINT memberships_default_location_id_fkey FOREIGN KEY (default_location_id) REFERENCES public.locations(id) ON DELETE SET NULL;

ALTER TABLE ONLY public.memberships
    ADD CONSTRAINT memberships_team_id_fkey FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.memberships
    ADD CONSTRAINT memberships_user_id_fkey FOREIGN KEY (user_id) REFERENCES public.users(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.ops_commerce_acknowledgements
    ADD CONSTRAINT ops_commerce_acknowledgements_source_sku_id_fkey FOREIGN KEY (source_sku_id) REFERENCES public.skus(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.ops_commerce_fulfillment_events
    ADD CONSTRAINT ops_commerce_fulfillment_events_company_id_fkey FOREIGN KEY (company_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.ops_commerce_fulfillment_events
    ADD CONSTRAINT ops_commerce_fulfillment_events_handoff_id_fkey FOREIGN KEY (handoff_id) REFERENCES public.ops_commerce_orders(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.ops_commerce_orders
    ADD CONSTRAINT ops_commerce_orders_company_id_fkey FOREIGN KEY (company_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.ops_commerce_orders
    ADD CONSTRAINT ops_commerce_orders_payment_journal_id_fkey FOREIGN KEY (payment_journal_id) REFERENCES public.journal_entries(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.ops_commerce_orders
    ADD CONSTRAINT ops_commerce_orders_sales_order_id_fkey FOREIGN KEY (sales_order_id) REFERENCES public.sales_orders(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.ops_commerce_refund_events
    ADD CONSTRAINT ops_commerce_refund_events_company_id_fkey FOREIGN KEY (company_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.ops_commerce_refund_events
    ADD CONSTRAINT ops_commerce_refund_events_financial_journal_id_fkey FOREIGN KEY (financial_journal_id) REFERENCES public.journal_entries(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.ops_commerce_refund_events
    ADD CONSTRAINT ops_commerce_refund_events_handoff_id_fkey FOREIGN KEY (handoff_id) REFERENCES public.ops_commerce_orders(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.ops_commerce_refund_events
    ADD CONSTRAINT ops_commerce_refund_events_refund_id_fkey FOREIGN KEY (refund_id) REFERENCES public.ops_commerce_refunds(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.ops_commerce_refunds
    ADD CONSTRAINT ops_commerce_refunds_company_id_fkey FOREIGN KEY (company_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.ops_commerce_refunds
    ADD CONSTRAINT ops_commerce_refunds_financial_journal_id_fkey FOREIGN KEY (financial_journal_id) REFERENCES public.journal_entries(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.ops_commerce_refunds
    ADD CONSTRAINT ops_commerce_refunds_handoff_id_fkey FOREIGN KEY (handoff_id) REFERENCES public.ops_commerce_orders(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.ops_commerce_refunds
    ADD CONSTRAINT ops_commerce_refunds_requested_by_user_id_fkey FOREIGN KEY (requested_by_user_id) REFERENCES public.users(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.ops_commerce_refunds
    ADD CONSTRAINT ops_commerce_refunds_sales_order_id_fkey FOREIGN KEY (sales_order_id) REFERENCES public.sales_orders(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.payment_allocations
    ADD CONSTRAINT payment_allocations_team_id_fkey FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.payment_reminder_sends
    ADD CONSTRAINT payment_reminder_sends_actor_user_id_fkey FOREIGN KEY (actor_user_id) REFERENCES public.users(id) ON DELETE SET NULL;

ALTER TABLE ONLY public.payment_reminder_sends
    ADD CONSTRAINT payment_reminder_sends_comms_message_id_fkey FOREIGN KEY (comms_message_id) REFERENCES public.comms_messages(id) ON DELETE SET NULL;

ALTER TABLE ONLY public.payment_reminder_sends
    ADD CONSTRAINT payment_reminder_sends_invoice_id_fkey FOREIGN KEY (invoice_id) REFERENCES public.tax_invoices(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.portal_access
    ADD CONSTRAINT portal_access_customer_id_fkey FOREIGN KEY (customer_id) REFERENCES public.customers(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.portal_access
    ADD CONSTRAINT portal_access_organisation_id_fkey FOREIGN KEY (organisation_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.portal_access
    ADD CONSTRAINT portal_access_portal_user_id_fkey FOREIGN KEY (portal_user_id) REFERENCES public.customer_portal_users(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.portal_invitations
    ADD CONSTRAINT portal_invitations_customer_id_fkey FOREIGN KEY (customer_id) REFERENCES public.customers(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.portal_invitations
    ADD CONSTRAINT portal_invitations_invited_by_user_id_fkey FOREIGN KEY (invited_by_user_id) REFERENCES public.users(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.portal_invitations
    ADD CONSTRAINT portal_invitations_organisation_id_fkey FOREIGN KEY (organisation_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.price_list_items
    ADD CONSTRAINT price_list_items_price_list_id_fkey FOREIGN KEY (price_list_id) REFERENCES public.price_lists(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.price_list_items
    ADD CONSTRAINT price_list_items_sku_id_fkey FOREIGN KEY (sku_id) REFERENCES public.skus(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.product_group_variants
    ADD CONSTRAINT product_group_variants_product_group_id_fkey FOREIGN KEY (product_group_id) REFERENCES public.product_groups(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.product_group_variants
    ADD CONSTRAINT product_group_variants_source_sku_id_fkey FOREIGN KEY (source_sku_id) REFERENCES public.skus(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.quote_lines
    ADD CONSTRAINT quote_lines_quote_id_fkey FOREIGN KEY (quote_id) REFERENCES public.quotes(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.quote_lines
    ADD CONSTRAINT quote_lines_sku_id_fkey FOREIGN KEY (sku_id) REFERENCES public.skus(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.quotes
    ADD CONSTRAINT quotes_created_by_user_id_fkey FOREIGN KEY (created_by_user_id) REFERENCES public.users(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.quotes
    ADD CONSTRAINT quotes_customer_id_fkey FOREIGN KEY (customer_id) REFERENCES public.customers(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.record_workspace_batches
    ADD CONSTRAINT record_workspace_batches_actor_user_id_fkey FOREIGN KEY (actor_user_id) REFERENCES public.users(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.record_workspace_batches
    ADD CONSTRAINT record_workspace_batches_team_id_fkey FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.sales_order_lines
    ADD CONSTRAINT sales_order_lines_hold_location_id_fkey FOREIGN KEY (hold_location_id) REFERENCES public.locations(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.sales_order_lines
    ADD CONSTRAINT sales_order_lines_sales_order_id_fkey FOREIGN KEY (sales_order_id) REFERENCES public.sales_orders(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.sales_order_lines
    ADD CONSTRAINT sales_order_lines_sku_id_fkey FOREIGN KEY (sku_id) REFERENCES public.skus(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.sales_order_payments
    ADD CONSTRAINT sales_order_payments_sales_order_id_fkey FOREIGN KEY (sales_order_id) REFERENCES public.sales_orders(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.sales_orders
    ADD CONSTRAINT sales_orders_created_by_user_id_fkey FOREIGN KEY (created_by_user_id) REFERENCES public.users(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.sales_orders
    ADD CONSTRAINT sales_orders_customer_id_fkey FOREIGN KEY (customer_id) REFERENCES public.customers(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.sales_orders
    ADD CONSTRAINT sales_orders_invoice_id_fkey FOREIGN KEY (invoice_id) REFERENCES public.tax_invoices(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.sales_orders
    ADD CONSTRAINT sales_orders_location_id_fkey FOREIGN KEY (location_id) REFERENCES public.locations(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.sales_orders
    ADD CONSTRAINT sales_orders_quote_id_fkey FOREIGN KEY (quote_id) REFERENCES public.quotes(id) ON DELETE SET NULL;

ALTER TABLE ONLY public.sales_staff
    ADD CONSTRAINT sales_staff_team_id_fkey FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.sku_categories
    ADD CONSTRAINT sku_categories_team_id_fkey FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.sku_materials
    ADD CONSTRAINT sku_materials_team_id_fkey FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.sku_supplier_prices
    ADD CONSTRAINT sku_supplier_prices_sku_id_fkey FOREIGN KEY (sku_id) REFERENCES public.skus(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.sku_supplier_prices
    ADD CONSTRAINT sku_supplier_prices_supplier_id_fkey FOREIGN KEY (supplier_id) REFERENCES public.suppliers(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.stock_reservation_changes
    ADD CONSTRAINT stock_reservation_changes_team_id_fkey FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.stock_reservations
    ADD CONSTRAINT stock_reservations_sku_id_fkey FOREIGN KEY (sku_id) REFERENCES public.skus(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.stock_reservations
    ADD CONSTRAINT stock_reservations_team_id_fkey FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.storefront_stock_request_reports
    ADD CONSTRAINT storefront_stock_request_reports_team_id_fkey FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.supplier_addresses
    ADD CONSTRAINT supplier_addresses_supplier_id_fkey FOREIGN KEY (supplier_id) REFERENCES public.suppliers(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.supplier_contacts
    ADD CONSTRAINT supplier_contacts_supplier_id_fkey FOREIGN KEY (supplier_id) REFERENCES public.suppliers(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.team_settings
    ADD CONSTRAINT team_settings_team_id_fkey FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.laybys
    ADD CONSTRAINT tenant_fk_01f99144267043cf FOREIGN KEY (team_id, customer_id) REFERENCES public.customers(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.archive_credit_note_lines
    ADD CONSTRAINT tenant_fk_0306228c41550c1d FOREIGN KEY (team_id, sku_id) REFERENCES public.skus(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.sales_orders
    ADD CONSTRAINT tenant_fk_04f5ae841c0c71fe FOREIGN KEY (team_id, invoice_id) REFERENCES public.tax_invoices(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.bank_import_lines
    ADD CONSTRAINT tenant_fk_06663684ee7a4289 FOREIGN KEY (team_id, import_id) REFERENCES public.bank_imports(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.bank_imports
    ADD CONSTRAINT tenant_fk_0697dfe452eb2880 FOREIGN KEY (team_id, account_id) REFERENCES public.accounts(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.bin_stock
    ADD CONSTRAINT tenant_fk_0841d6c7a69b9b9f FOREIGN KEY (team_id, bin_id) REFERENCES public.location_bins(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.stock_return_lines
    ADD CONSTRAINT tenant_fk_0bfab54f4853573a FOREIGN KEY (team_id, sku_id) REFERENCES public.skus(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.ops_commerce_refund_events
    ADD CONSTRAINT tenant_fk_0ede6705f9bab1ff FOREIGN KEY (team_id, financial_journal_id) REFERENCES public.journal_entries(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.role_permissions
    ADD CONSTRAINT tenant_fk_0f0366b3b6d2a8fb FOREIGN KEY (team_id, role_id) REFERENCES public.roles(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.customer_portal_users
    ADD CONSTRAINT tenant_fk_1198d6a4c49b51c1 FOREIGN KEY (team_id, customer_id) REFERENCES public.customers(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.unit_cost_audit
    ADD CONSTRAINT tenant_fk_125c36583ad320d8 FOREIGN KEY (team_id, location_id) REFERENCES public.locations(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.transfer_lines
    ADD CONSTRAINT tenant_fk_12badccf546bfcb3 FOREIGN KEY (team_id, sku_id) REFERENCES public.skus(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.ops_commerce_refund_events
    ADD CONSTRAINT tenant_fk_150a37aab746d304 FOREIGN KEY (team_id, handoff_id) REFERENCES public.ops_commerce_orders(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.journal_lines
    ADD CONSTRAINT tenant_fk_15f2e19de9ce6442 FOREIGN KEY (team_id, entry_id) REFERENCES public.journal_entries(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.sku_supplier_prices
    ADD CONSTRAINT tenant_fk_18b1f2071f3183ea FOREIGN KEY (team_id, sku_id) REFERENCES public.skus(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.stocktake_lines
    ADD CONSTRAINT tenant_fk_18cd58637cc51627 FOREIGN KEY (team_id, stocktake_id) REFERENCES public.stocktakes(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.sku_bom_lines
    ADD CONSTRAINT tenant_fk_1e02899747106d18 FOREIGN KEY (team_id, parent_sku_id) REFERENCES public.skus(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.transfers
    ADD CONSTRAINT tenant_fk_1f3691d82702fe5b FOREIGN KEY (team_id, from_location_id) REFERENCES public.locations(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.picks
    ADD CONSTRAINT tenant_fk_1f9b9946548bfc48 FOREIGN KEY (team_id, staging_location_id) REFERENCES public.locations(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.location_stock
    ADD CONSTRAINT tenant_fk_218459e8b5f7e991 FOREIGN KEY (team_id, sku_id) REFERENCES public.skus(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.sales_orders
    ADD CONSTRAINT tenant_fk_22cdd723e2e0a28c FOREIGN KEY (team_id, customer_id) REFERENCES public.customers(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.sales_order_lines
    ADD CONSTRAINT tenant_fk_23c3d1bd5f5308fa FOREIGN KEY (team_id, sku_id) REFERENCES public.skus(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.po_lines
    ADD CONSTRAINT tenant_fk_24a82c3ab6affeda FOREIGN KEY (team_id, sku_id) REFERENCES public.skus(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.layby_payments
    ADD CONSTRAINT tenant_fk_25ffa4c25d42276b FOREIGN KEY (team_id, layby_id) REFERENCES public.laybys(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.purchase_orders
    ADD CONSTRAINT tenant_fk_281fbd118e74555c FOREIGN KEY (team_id, received_location_id) REFERENCES public.locations(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.quote_lines
    ADD CONSTRAINT tenant_fk_29effd0725a5dc27 FOREIGN KEY (team_id, quote_id) REFERENCES public.quotes(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.stock_adjustments
    ADD CONSTRAINT tenant_fk_29f6685637ccb343 FOREIGN KEY (team_id, location_id) REFERENCES public.locations(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.sales_order_lines
    ADD CONSTRAINT tenant_fk_2a71ea3200c2fd42 FOREIGN KEY (team_id, hold_location_id) REFERENCES public.locations(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.pick_allocations
    ADD CONSTRAINT tenant_fk_2fa845d85a53b723 FOREIGN KEY (team_id, pick_line_id) REFERENCES public.pick_lines(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.users
    ADD CONSTRAINT tenant_fk_33aab9c8be1226b5 FOREIGN KEY (team_id, default_location_id) REFERENCES public.locations(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.stocktake_lines
    ADD CONSTRAINT tenant_fk_3445f761de521d05 FOREIGN KEY (team_id, sku_id) REFERENCES public.skus(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.journal_entries
    ADD CONSTRAINT tenant_fk_362bd7704f3c090b FOREIGN KEY (team_id, voided_by_id) REFERENCES public.journal_entries(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.picks
    ADD CONSTRAINT tenant_fk_37ae88809bd56c68 FOREIGN KEY (team_id, customer_id) REFERENCES public.customers(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.pick_lines
    ADD CONSTRAINT tenant_fk_37dab9dcb189ba7d FOREIGN KEY (team_id, sku_id) REFERENCES public.skus(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.stock_returns
    ADD CONSTRAINT tenant_fk_3a848ec0b62e9a63 FOREIGN KEY (team_id, invoice_id) REFERENCES public.tax_invoices(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.ops_commerce_orders
    ADD CONSTRAINT tenant_fk_3adb3b04e003c018 FOREIGN KEY (team_id, payment_journal_id) REFERENCES public.journal_entries(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.bills
    ADD CONSTRAINT tenant_fk_3e6d9003d90d1e0b FOREIGN KEY (team_id, supplier_id) REFERENCES public.suppliers(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.po_lines
    ADD CONSTRAINT tenant_fk_3eee16565404e860 FOREIGN KEY (team_id, po_id) REFERENCES public.purchase_orders(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.landing_bills
    ADD CONSTRAINT tenant_fk_3effa5034639be0c FOREIGN KEY (team_id, po_id) REFERENCES public.purchase_orders(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.location_stock
    ADD CONSTRAINT tenant_fk_41be00ff69362532 FOREIGN KEY (team_id, location_id) REFERENCES public.locations(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.credit_notes
    ADD CONSTRAINT tenant_fk_41e096296c6842f7 FOREIGN KEY (team_id, invoice_id) REFERENCES public.tax_invoices(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.stocktakes
    ADD CONSTRAINT tenant_fk_42656933bd3ec561 FOREIGN KEY (team_id, location_id) REFERENCES public.locations(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.payments
    ADD CONSTRAINT tenant_fk_441ec2e1f5158eaa FOREIGN KEY (team_id, invoice_id) REFERENCES public.tax_invoices(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.sales_orders
    ADD CONSTRAINT tenant_fk_47222b99525c811d FOREIGN KEY (team_id, location_id) REFERENCES public.locations(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.transfer_lines
    ADD CONSTRAINT tenant_fk_49e8f7f75049cf60 FOREIGN KEY (team_id, transfer_id) REFERENCES public.transfers(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.delivery_lines
    ADD CONSTRAINT tenant_fk_4a89993102c5df71 FOREIGN KEY (team_id, delivery_id) REFERENCES public.deliveries(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.layby_lines
    ADD CONSTRAINT tenant_fk_4cd5053469010e73 FOREIGN KEY (team_id, layby_id) REFERENCES public.laybys(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.journal_lines
    ADD CONSTRAINT tenant_fk_4da58831fc2db99e FOREIGN KEY (team_id, account_id) REFERENCES public.accounts(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.bill_lines
    ADD CONSTRAINT tenant_fk_553d052ddb9a6af2 FOREIGN KEY (team_id, bill_id) REFERENCES public.bills(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.laybys
    ADD CONSTRAINT tenant_fk_557ac70b413efd67 FOREIGN KEY (team_id, invoice_id) REFERENCES public.tax_invoices(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.bank_import_line_allocations
    ADD CONSTRAINT tenant_fk_58674eaeb823131a FOREIGN KEY (team_id, payment_id) REFERENCES public.payments(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.stock_return_lines
    ADD CONSTRAINT tenant_fk_590605706dd6e3cd FOREIGN KEY (team_id, return_id) REFERENCES public.stock_returns(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.bin_stock
    ADD CONSTRAINT tenant_fk_595049db3fd06cf1 FOREIGN KEY (team_id, sku_id) REFERENCES public.skus(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.ops_commerce_acknowledgements
    ADD CONSTRAINT tenant_fk_5a45e8a8cdc053cf FOREIGN KEY (team_id, source_sku_id) REFERENCES public.skus(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.supplier_contacts
    ADD CONSTRAINT tenant_fk_5c717c1d4725449f FOREIGN KEY (team_id, supplier_id) REFERENCES public.suppliers(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.stock_adjustment_lines
    ADD CONSTRAINT tenant_fk_5c7539999025c4f6 FOREIGN KEY (team_id, adjustment_id) REFERENCES public.stock_adjustments(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.archive_credit_notes
    ADD CONSTRAINT tenant_fk_654eeea9cde7f682 FOREIGN KEY (team_id, customer_id) REFERENCES public.customers(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.stock_returns
    ADD CONSTRAINT tenant_fk_6bea073b524847d5 FOREIGN KEY (team_id, credit_note_id) REFERENCES public.credit_notes(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.repeating_invoice_lines
    ADD CONSTRAINT tenant_fk_6c963a4ed68dbef9 FOREIGN KEY (team_id, schedule_id) REFERENCES public.repeating_invoices(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.laybys
    ADD CONSTRAINT tenant_fk_7165cba9249b9580 FOREIGN KEY (team_id, location_id) REFERENCES public.locations(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.unit_cost_audit
    ADD CONSTRAINT tenant_fk_71bb2cac8d4ace2a FOREIGN KEY (team_id, po_id) REFERENCES public.purchase_orders(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.stock_adjustment_lines
    ADD CONSTRAINT tenant_fk_73117f918db8e48b FOREIGN KEY (team_id, sku_id) REFERENCES public.skus(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.ops_commerce_refunds
    ADD CONSTRAINT tenant_fk_7674b2bc5c48e77d FOREIGN KEY (team_id, handoff_id) REFERENCES public.ops_commerce_orders(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.team_settings
    ADD CONSTRAINT tenant_fk_7d110aca1f606956 FOREIGN KEY (team_id, default_receive_location_id) REFERENCES public.locations(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.vat201_period_events
    ADD CONSTRAINT tenant_fk_7d9797a44b6c3172 FOREIGN KEY (team_id, period_id) REFERENCES public.vat201_periods(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.deliveries
    ADD CONSTRAINT tenant_fk_7f04f290e09638f4 FOREIGN KEY (team_id, location_id) REFERENCES public.locations(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.transfer_lines
    ADD CONSTRAINT tenant_fk_8009897fcccdd11c FOREIGN KEY (team_id, from_bin_id) REFERENCES public.location_bins(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.quote_lines
    ADD CONSTRAINT tenant_fk_801a37568040c8ee FOREIGN KEY (team_id, sku_id) REFERENCES public.skus(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.payments
    ADD CONSTRAINT tenant_fk_81655e24f51754ff FOREIGN KEY (team_id, bill_id) REFERENCES public.bills(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.bank_import_lines
    ADD CONSTRAINT tenant_fk_83980585972f55fe FOREIGN KEY (team_id, matched_payment_id) REFERENCES public.payments(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.pick_allocations
    ADD CONSTRAINT tenant_fk_83eef12341453549 FOREIGN KEY (team_id, location_id) REFERENCES public.locations(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.price_list_items
    ADD CONSTRAINT tenant_fk_84a5e6dc102afce8 FOREIGN KEY (team_id, price_list_id) REFERENCES public.price_lists(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.customers
    ADD CONSTRAINT tenant_fk_85590518902f28d0 FOREIGN KEY (team_id, price_list_id) REFERENCES public.price_lists(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.payment_reminder_sends
    ADD CONSTRAINT tenant_fk_862df0b18b6836e5 FOREIGN KEY (team_id, invoice_id) REFERENCES public.tax_invoices(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.stock_returns
    ADD CONSTRAINT tenant_fk_88447f8a1b35e541 FOREIGN KEY (team_id, location_id) REFERENCES public.locations(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.unit_cost_audit
    ADD CONSTRAINT tenant_fk_8935a584fbd831b0 FOREIGN KEY (team_id, sku_id) REFERENCES public.skus(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.bank_import_lines
    ADD CONSTRAINT tenant_fk_89b5fe15f6fc1511 FOREIGN KEY (team_id, matched_journal_id) REFERENCES public.journal_entries(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.stock_return_lines
    ADD CONSTRAINT tenant_fk_8bc503eae72754fd FOREIGN KEY (team_id, invoice_line_id) REFERENCES public.invoice_lines(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.proformas
    ADD CONSTRAINT tenant_fk_8bf335599bfcbb87 FOREIGN KEY (team_id, supplier_id) REFERENCES public.suppliers(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.ops_commerce_refund_events
    ADD CONSTRAINT tenant_fk_8eca17a6a1d877b6 FOREIGN KEY (team_id, refund_id) REFERENCES public.ops_commerce_refunds(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.deliveries
    ADD CONSTRAINT tenant_fk_90158a2f909f7bfa FOREIGN KEY (team_id, layby_id) REFERENCES public.laybys(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.transfers
    ADD CONSTRAINT tenant_fk_94a391736dc690dc FOREIGN KEY (team_id, to_location_id) REFERENCES public.locations(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.bills
    ADD CONSTRAINT tenant_fk_976937564d6d3f17 FOREIGN KEY (team_id, purchase_order_id) REFERENCES public.purchase_orders(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.picks
    ADD CONSTRAINT tenant_fk_9bb27576f9a26aa8 FOREIGN KEY (team_id, kit_sku_id) REFERENCES public.skus(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.team_settings
    ADD CONSTRAINT tenant_fk_a5d0e4a60e15a730 FOREIGN KEY (team_id, default_till_location_id) REFERENCES public.locations(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.bank_rules
    ADD CONSTRAINT tenant_fk_a67720bbbacbaef2 FOREIGN KEY (team_id, bank_account_id) REFERENCES public.accounts(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.tax_invoices
    ADD CONSTRAINT tenant_fk_a7ca135bb816ba5f FOREIGN KEY (team_id, customer_id) REFERENCES public.customers(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.product_group_variants
    ADD CONSTRAINT tenant_fk_adf88589c001c7cd FOREIGN KEY (team_id, product_group_id) REFERENCES public.product_groups(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.repeating_invoices
    ADD CONSTRAINT tenant_fk_ae329fe38a772a05 FOREIGN KEY (team_id, customer_id) REFERENCES public.customers(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.ops_commerce_orders
    ADD CONSTRAINT tenant_fk_af1a797a8ca365cc FOREIGN KEY (team_id, sales_order_id) REFERENCES public.sales_orders(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.picks
    ADD CONSTRAINT tenant_fk_af903c963fa3d64e FOREIGN KEY (team_id, sales_order_line_id) REFERENCES public.sales_order_lines(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.ops_commerce_refunds
    ADD CONSTRAINT tenant_fk_b14ba1e47c5169a4 FOREIGN KEY (team_id, sales_order_id) REFERENCES public.sales_orders(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.invoice_lines
    ADD CONSTRAINT tenant_fk_b4ba8fb0afe2f368 FOREIGN KEY (team_id, sku_id) REFERENCES public.skus(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.skus
    ADD CONSTRAINT tenant_fk_b7c0810f91db7420 FOREIGN KEY (team_id, preferred_supplier_id) REFERENCES public.suppliers(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.deliveries
    ADD CONSTRAINT tenant_fk_b929aa45759d5776 FOREIGN KEY (team_id, sales_order_id) REFERENCES public.sales_orders(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.sku_supplier_prices
    ADD CONSTRAINT tenant_fk_b9d3a544139f7f0e FOREIGN KEY (team_id, supplier_id) REFERENCES public.suppliers(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.sales_order_payments
    ADD CONSTRAINT tenant_fk_baa2c1b7715578af FOREIGN KEY (team_id, sales_order_id) REFERENCES public.sales_orders(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.invoice_lines
    ADD CONSTRAINT tenant_fk_bb6a34bb3f5e1f01 FOREIGN KEY (team_id, invoice_id) REFERENCES public.tax_invoices(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.purchase_orders
    ADD CONSTRAINT tenant_fk_bd30be65d12d0120 FOREIGN KEY (team_id, supplier_id) REFERENCES public.suppliers(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.price_list_items
    ADD CONSTRAINT tenant_fk_c2fa12707b924096 FOREIGN KEY (team_id, sku_id) REFERENCES public.skus(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.layby_lines
    ADD CONSTRAINT tenant_fk_c68f0e4d688246bd FOREIGN KEY (team_id, sku_id) REFERENCES public.skus(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.transfer_lines
    ADD CONSTRAINT tenant_fk_c788246f1971890f FOREIGN KEY (team_id, to_bin_id) REFERENCES public.location_bins(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.quotes
    ADD CONSTRAINT tenant_fk_ca6467ea2cdc2f4e FOREIGN KEY (team_id, customer_id) REFERENCES public.customers(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.ops_commerce_refunds
    ADD CONSTRAINT tenant_fk_cf8923e9a1d441a8 FOREIGN KEY (team_id, financial_journal_id) REFERENCES public.journal_entries(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.picks
    ADD CONSTRAINT tenant_fk_cff6d35bc5547e52 FOREIGN KEY (team_id, invoice_id) REFERENCES public.tax_invoices(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.cin7_import_runs
    ADD CONSTRAINT tenant_fk_d224bb0dfab90d8c FOREIGN KEY (team_id, dry_run_id) REFERENCES public.cin7_import_runs(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.customer_contacts
    ADD CONSTRAINT tenant_fk_d2c9df35d16682ca FOREIGN KEY (team_id, customer_id) REFERENCES public.customers(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.product_group_variants
    ADD CONSTRAINT tenant_fk_d5ddf63935ee1506 FOREIGN KEY (team_id, source_sku_id) REFERENCES public.skus(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.delivery_lines
    ADD CONSTRAINT tenant_fk_d793342ebd45f6d5 FOREIGN KEY (team_id, sku_id) REFERENCES public.skus(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.payment_reminder_sends
    ADD CONSTRAINT tenant_fk_d89f1593eeedc6c1 FOREIGN KEY (team_id, comms_message_id) REFERENCES public.comms_messages(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.memberships
    ADD CONSTRAINT tenant_fk_d8eab8dbfd8af957 FOREIGN KEY (team_id, default_location_id) REFERENCES public.locations(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.sales_orders
    ADD CONSTRAINT tenant_fk_dbfb1c4610f6da40 FOREIGN KEY (team_id, quote_id) REFERENCES public.quotes(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.bank_import_line_allocations
    ADD CONSTRAINT tenant_fk_dde3ef1c4abf96ba FOREIGN KEY (team_id, line_id) REFERENCES public.bank_import_lines(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.bank_rules
    ADD CONSTRAINT tenant_fk_e32359c86c5fb5a5 FOREIGN KEY (team_id, target_account_id) REFERENCES public.accounts(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.customer_addresses
    ADD CONSTRAINT tenant_fk_e3e530bf100fbc41 FOREIGN KEY (team_id, customer_id) REFERENCES public.customers(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.deliveries
    ADD CONSTRAINT tenant_fk_e7aaa31ec103d708 FOREIGN KEY (team_id, invoice_id) REFERENCES public.tax_invoices(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.archive_credit_note_lines
    ADD CONSTRAINT tenant_fk_eb040e3848f54a18 FOREIGN KEY (team_id, credit_note_id) REFERENCES public.archive_credit_notes(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.unit_cost_audit
    ADD CONSTRAINT tenant_fk_eb2d35353001bf1a FOREIGN KEY (team_id, po_line_id) REFERENCES public.po_lines(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.purchase_orders
    ADD CONSTRAINT tenant_fk_ec121fc44da08e9e FOREIGN KEY (team_id, proforma_id) REFERENCES public.proformas(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.pick_lines
    ADD CONSTRAINT tenant_fk_ec364d4cf01beb49 FOREIGN KEY (team_id, pick_id) REFERENCES public.picks(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.location_bins
    ADD CONSTRAINT tenant_fk_ecac0c63611a0de3 FOREIGN KEY (team_id, location_id) REFERENCES public.locations(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.transfers
    ADD CONSTRAINT tenant_fk_ef0957b21f63d8da FOREIGN KEY (team_id, pick_id) REFERENCES public.picks(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.sales_order_lines
    ADD CONSTRAINT tenant_fk_f1c637e5775375a6 FOREIGN KEY (team_id, sales_order_id) REFERENCES public.sales_orders(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.sku_bom_lines
    ADD CONSTRAINT tenant_fk_f736448a224a38c3 FOREIGN KEY (team_id, component_sku_id) REFERENCES public.skus(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.sku_stock
    ADD CONSTRAINT tenant_fk_fa8ca88e26406f5e FOREIGN KEY (team_id, sku_id) REFERENCES public.skus(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.supplier_addresses
    ADD CONSTRAINT tenant_fk_fb0caa831d89889b FOREIGN KEY (team_id, supplier_id) REFERENCES public.suppliers(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.ops_commerce_fulfillment_events
    ADD CONSTRAINT tenant_fk_fb1303866ed0d941 FOREIGN KEY (team_id, handoff_id) REFERENCES public.ops_commerce_orders(team_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY public.tenant_invitations
    ADD CONSTRAINT tenant_invitations_invited_by_user_id_fkey FOREIGN KEY (invited_by_user_id) REFERENCES public.users(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.tenant_invitations
    ADD CONSTRAINT tenant_invitations_team_id_fkey FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.tenant_provisioning_attempts
    ADD CONSTRAINT tenant_provisioning_attempts_result_team_id_fkey FOREIGN KEY (result_team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.till_baskets
    ADD CONSTRAINT till_baskets_team_id_fkey FOREIGN KEY (team_id) REFERENCES public.teams(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.till_baskets
    ADD CONSTRAINT till_baskets_user_id_fkey FOREIGN KEY (user_id) REFERENCES public.users(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.unit_cost_audit
    ADD CONSTRAINT unit_cost_audit_changed_by_user_id_fkey FOREIGN KEY (changed_by_user_id) REFERENCES public.users(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.unit_cost_audit
    ADD CONSTRAINT unit_cost_audit_location_id_fkey FOREIGN KEY (location_id) REFERENCES public.locations(id) ON DELETE SET NULL;

ALTER TABLE ONLY public.unit_cost_audit
    ADD CONSTRAINT unit_cost_audit_po_id_fkey FOREIGN KEY (po_id) REFERENCES public.purchase_orders(id) ON DELETE SET NULL;

ALTER TABLE ONLY public.unit_cost_audit
    ADD CONSTRAINT unit_cost_audit_po_line_id_fkey FOREIGN KEY (po_line_id) REFERENCES public.po_lines(id) ON DELETE SET NULL;

ALTER TABLE ONLY public.unit_cost_audit
    ADD CONSTRAINT unit_cost_audit_sku_id_fkey FOREIGN KEY (sku_id) REFERENCES public.skus(id) ON DELETE CASCADE;

CREATE POLICY organisation_isolation ON public.accounts USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.archive_credit_note_lines USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.archive_credit_notes USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.bank_import_line_allocations USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.bank_import_lines USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.bank_imports USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.bank_rules USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.bill_attachments USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.bill_lines USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.bills USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.bin_stock USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.books_events USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.books_period_events USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.books_periods USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.category_account_maps USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.cin7_import_runs USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.comms_messages USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.credit_notes USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.customer_addresses USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.customer_contacts USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.customer_portal_users USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.customers USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.deliveries USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.delivery_lines USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.document_sequences USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.held_sale_operations USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.held_sales USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.home_layouts USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.invoice_lines USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.journal_entries USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.journal_lines USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.landing_bills USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.layby_lines USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.layby_payments USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.laybys USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.location_bins USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.location_stock USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.locations USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.materials USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.mcp_action_activity USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.mcp_operations USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.mcp_token_activity USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.mcp_tokens USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.ops_commerce_acknowledgements USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.ops_commerce_fulfillment_events USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.ops_commerce_orders USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.ops_commerce_refund_events USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.ops_commerce_refunds USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.payment_allocations USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.payment_reminder_sends USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.payment_terms USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.payments USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.pick_allocations USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.pick_lines USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.picks USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.po_lines USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.price_list_items USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.price_lists USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.product_group_variants USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.product_groups USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.proformas USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.purchase_orders USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.quote_lines USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.quotes USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.record_workspace_batches USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.repeating_invoice_lines USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.repeating_invoices USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.role_permissions USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.roles USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.sales_order_lines USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.sales_order_payments USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.sales_orders USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.sales_staff USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.sku_bom_lines USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.sku_categories USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.sku_materials USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.sku_stock USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.sku_supplier_prices USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.skus USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.stock_adjustment_lines USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.stock_adjustments USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.stock_reservation_changes USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.stock_reservations USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.stock_return_lines USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.stock_returns USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.stocktake_lines USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.stocktakes USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.storefront_stock_request_reports USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.supplier_addresses USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.supplier_contacts USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.suppliers USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.tax_invoices USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.tax_rules USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.team_settings USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.tenant_invitations USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.till_baskets USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.transfer_lines USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.transfers USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.unit_cost_audit USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.vat201_period_events USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

CREATE POLICY organisation_isolation ON public.vat201_periods USING ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid)) WITH CHECK ((team_id = (NULLIF(current_setting('app.tenant_id'::text, true), ''::text))::uuid));

-- Reference rows the Alembic chain inserts into an empty database (one home team and its
-- starting lists). Ids are random and times are the install time, as in Python; the five role
-- ids are the fixed uuid5 values of migration 033.

INSERT INTO public.teams (id, name, created_at, updated_at, slug, status, clerk_org_id, storefront_curated_catalogue)
VALUES (gen_random_uuid(), 'Firstout', timezone('utc', now()), timezone('utc', now()), 'firstout', 'active', NULL, false);

INSERT INTO public.locations (id, name, type, is_archived, archived_at, created_at, updated_at, team_id)
SELECT gen_random_uuid(), v.name, v.type, false, NULL, timezone('utc', now()), timezone('utc', now()), t.id
FROM public.teams t CROSS JOIN (VALUES
    ('Bedfordview', 'showroom'),
    ('Kramerville', 'warehouse')
) AS v (name, type);

INSERT INTO public.location_bins (id, location_id, code, row_code, bay, level, is_default, is_archived, archived_at, created_at, updated_at, team_id)
SELECT gen_random_uuid(), l.id, 'FLOOR', 'F', 1, 1, true, false, NULL, timezone('utc', now()), timezone('utc', now()), l.team_id
FROM public.locations l;

INSERT INTO public.accounts (id, code, name, type, is_system, is_archived, created_at, updated_at, tax_treatment, is_bank, team_id)
SELECT gen_random_uuid(), v.code, v.name, v.type, true, false, timezone('utc', now()), timezone('utc', now()), v.tax_treatment, v.is_bank, t.id
FROM public.teams t CROSS JOIN (VALUES
    ('1100', 'Bank', 'asset', 'none', true),
    ('1110', 'Credit card', 'asset', 'none', true),
    ('1120', 'Petty cash', 'asset', 'none', true),
    ('1130', 'Inventory clearing', 'asset', 'none', true),
    ('1140', 'Supplier clearing', 'asset', 'none', true),
    ('1150', 'Storefront gateway clearing', 'asset', 'none', false),
    ('1200', 'Accounts receivable', 'asset', 'none', false),
    ('1300', 'Inventory', 'asset', 'none', false),
    ('2100', 'Accounts payable', 'liability', 'none', false),
    ('2200', 'VAT control', 'liability', 'none', false),
    ('2300', 'Customer deposits', 'liability', 'none', false),
    ('3000', 'Opening balances', 'equity', 'none', false),
    ('4000', 'Sales', 'income', 'vat15', false),
    ('4010', 'Sales – Seating', 'income', 'vat15', false),
    ('4020', 'Sales – Tables', 'income', 'vat15', false),
    ('4030', 'Sales – Storage', 'income', 'vat15', false),
    ('4040', 'Sales – Decor', 'income', 'vat15', false),
    ('4050', 'Sales – Bedroom', 'income', 'vat15', false),
    ('4060', 'Sales – Dining', 'income', 'vat15', false),
    ('4070', 'Sales – Outdoor', 'income', 'vat15', false),
    ('5000', 'Cost of goods sold', 'expense', 'vat15', false),
    ('5010', 'COGS – Seating', 'expense', 'vat15', false),
    ('5020', 'COGS – Tables', 'expense', 'vat15', false),
    ('5030', 'COGS – Storage', 'expense', 'vat15', false),
    ('5040', 'COGS – Decor', 'expense', 'vat15', false),
    ('5050', 'COGS – Bedroom', 'expense', 'vat15', false),
    ('5060', 'COGS – Dining', 'expense', 'vat15', false),
    ('5070', 'COGS – Outdoor', 'expense', 'vat15', false),
    ('5110', 'Stock adj – Seating', 'expense', 'vat15', false),
    ('5120', 'Stock adj – Tables', 'expense', 'vat15', false),
    ('5130', 'Stock adj – Storage', 'expense', 'vat15', false),
    ('5140', 'Stock adj – Decor', 'expense', 'vat15', false),
    ('5150', 'Stock adj – Bedroom', 'expense', 'vat15', false),
    ('5160', 'Stock adj – Dining', 'expense', 'vat15', false),
    ('5170', 'Stock adj – Outdoor', 'expense', 'vat15', false),
    ('5210', 'Count var – Seating', 'expense', 'vat15', false),
    ('5220', 'Count var – Tables', 'expense', 'vat15', false),
    ('5230', 'Count var – Storage', 'expense', 'vat15', false),
    ('5240', 'Count var – Decor', 'expense', 'vat15', false),
    ('5250', 'Count var – Bedroom', 'expense', 'vat15', false),
    ('5260', 'Count var – Dining', 'expense', 'vat15', false),
    ('5270', 'Count var – Outdoor', 'expense', 'vat15', false),
    ('6100', 'Foreign exchange gain/loss', 'expense', 'vat15', false)
) AS v (code, name, type, tax_treatment, is_bank);

INSERT INTO public.category_account_maps (id, category, sales_code, cogs_code, stock_adj_code, count_var_code, created_at, updated_at, team_id)
SELECT gen_random_uuid(), v.category, v.sales_code, v.cogs_code, v.stock_adj_code, v.count_var_code, timezone('utc', now()), timezone('utc', now()), t.id
FROM public.teams t CROSS JOIN (VALUES
    ('Seating', '4010', '5010', '5110', '5210'),
    ('Tables', '4020', '5020', '5120', '5220'),
    ('Storage', '4030', '5030', '5130', '5230'),
    ('Decor', '4040', '5040', '5140', '5240'),
    ('Bedroom', '4050', '5050', '5150', '5250'),
    ('Dining', '4060', '5060', '5160', '5260'),
    ('Outdoor', '4070', '5070', '5170', '5270')
) AS v (category, sales_code, cogs_code, stock_adj_code, count_var_code);

INSERT INTO public.sku_categories (id, team_id, name, parent_id, shop_category, is_archived, archived_at, created_at, updated_at)
SELECT gen_random_uuid(), t.id, v.name, NULL, v.shop_category, false, NULL, timezone('utc', now()), timezone('utc', now())
FROM public.teams t CROSS JOIN (VALUES
    ('Bedroom', 'bedroom'),
    ('Decor', NULL),
    ('Dining', NULL),
    ('Outdoor', NULL),
    ('Seating', NULL),
    ('Storage', NULL),
    ('Tables', NULL)
) AS v (name, shop_category);

INSERT INTO public.materials (id, team_id, name, family, is_archived, archived_at, created_at, updated_at)
SELECT gen_random_uuid(), t.id, v.name, v.family, false, NULL, timezone('utc', now()), timezone('utc', now())
FROM public.teams t CROSS JOIN (VALUES
    ('Aluminium', 'metal'),
    ('Ash', 'wood'),
    ('Beech', 'wood'),
    ('Bouclé', 'fabric'),
    ('Brass', 'metal'),
    ('Glass', 'glass'),
    ('Leather', 'leather'),
    ('Linen', 'fabric'),
    ('Marble', 'stone'),
    ('Oak', 'wood'),
    ('Pine', 'wood'),
    ('Rattan', 'woven'),
    ('Steel', 'metal'),
    ('Teak', 'wood'),
    ('Travertine', 'stone'),
    ('Velvet', 'fabric'),
    ('Walnut', 'wood'),
    ('Wool', 'fabric')
) AS v (name, family);

INSERT INTO public.roles (id, slug, name, is_system, is_owner_preset, created_at, updated_at, team_id)
SELECT v.id::uuid, v.slug, v.name, true, v.is_owner_preset, timezone('utc', now()), timezone('utc', now()), t.id
FROM public.teams t CROSS JOIN (VALUES
    ('8af995cb-6f39-5961-9484-b83be72844f7', 'books', 'Books', false),
    ('04fcb2b9-51c1-5997-aa4f-4ec85bc15b95', 'buyer', 'Buyer', false),
    ('c31286db-3d93-5f5d-977d-7cd9da70218d', 'owner', 'Owner', true),
    ('9e862ef3-ffdb-567c-9b9c-152a9bb30c52', 'till', 'Till', false),
    ('9176b19a-0eb3-5c55-b1bc-ba7fec81206a', 'warehouse', 'Warehouse', false)
) AS v (id, slug, name, is_owner_preset);

INSERT INTO public.role_permissions (role_id, key, team_id)
SELECT r.id, v.key, r.team_id
FROM public.roles r JOIN (VALUES
    ('books', 'books.journals'),
    ('books', 'books.mutate'),
    ('books', 'sales.customers'),
    ('books', 'sales.refunds'),
    ('books', 'stock.cost.view'),
    ('buyer', 'catalogue.mutate'),
    ('buyer', 'po.raise'),
    ('buyer', 'stock.cost.view'),
    ('owner', 'books.journals'),
    ('owner', 'books.mutate'),
    ('owner', 'catalogue.mutate'),
    ('owner', 'po.raise'),
    ('owner', 'sales.customers'),
    ('owner', 'sales.deliveries'),
    ('owner', 'sales.laybys'),
    ('owner', 'sales.orders'),
    ('owner', 'sales.price_override'),
    ('owner', 'sales.quotes'),
    ('owner', 'sales.refunds'),
    ('owner', 'sales.returns'),
    ('owner', 'settings.mutate'),
    ('owner', 'stock.adjust'),
    ('owner', 'stock.cost.view'),
    ('owner', 'stock.receive'),
    ('owner', 'stock.transfer'),
    ('owner', 'till.discount'),
    ('owner', 'till.sell'),
    ('owner', 'users.manage'),
    ('till', 'sales.customers'),
    ('till', 'sales.deliveries'),
    ('till', 'sales.laybys'),
    ('till', 'sales.orders'),
    ('till', 'sales.quotes'),
    ('till', 'sales.returns'),
    ('till', 'till.discount'),
    ('till', 'till.sell'),
    ('warehouse', 'sales.deliveries'),
    ('warehouse', 'sales.quotes'),
    ('warehouse', 'sales.returns'),
    ('warehouse', 'stock.adjust'),
    ('warehouse', 'stock.receive'),
    ('warehouse', 'stock.transfer'),
    ('warehouse', 'till.discount')
) AS v (slug, key) ON v.slug = r.slug;
