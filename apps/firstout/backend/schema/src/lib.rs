// @generated automatically by Diesel CLI.

diesel::table! {
    accounts (id) {
        id -> Uuid,
        #[max_length = 16]
        code -> Varchar,
        #[max_length = 255]
        name -> Varchar,
        #[sql_name = "type"]
        #[max_length = 32]
        type_ -> Varchar,
        is_system -> Bool,
        is_archived -> Bool,
        created_at -> Timestamp,
        updated_at -> Timestamp,
        #[max_length = 16]
        tax_treatment -> Varchar,
        is_bank -> Bool,
        team_id -> Uuid,
    }
}

diesel::table! {
    archive_credit_note_lines (id) {
        id -> Uuid,
        created_at -> Timestamp,
        updated_at -> Timestamp,
        credit_note_id -> Uuid,
        sku_id -> Nullable<Uuid>,
        #[max_length = 128]
        sku_code -> Nullable<Varchar>,
        description -> Text,
        qty -> Numeric,
        ex_vat -> Numeric,
        vat_amount -> Numeric,
        inc_vat -> Numeric,
        sort_order -> Int4,
        team_id -> Uuid,
    }
}

diesel::table! {
    archive_credit_notes (id) {
        id -> Uuid,
        created_at -> Timestamp,
        updated_at -> Timestamp,
        #[max_length = 64]
        document_number -> Varchar,
        customer_id -> Nullable<Uuid>,
        issue_date -> Date,
        subtotal_ex_vat -> Numeric,
        vat_amount -> Numeric,
        total_inc_vat -> Numeric,
        #[max_length = 32]
        source -> Varchar,
        team_id -> Uuid,
        cin7_source_payload -> Nullable<Jsonb>,
    }
}

diesel::table! {
    bank_import_line_allocations (id) {
        id -> Uuid,
        created_at -> Timestamp,
        updated_at -> Timestamp,
        line_id -> Uuid,
        payment_id -> Uuid,
        amount_zar -> Numeric,
        #[max_length = 128]
        document_number -> Varchar,
        team_id -> Uuid,
    }
}

diesel::table! {
    bank_import_lines (id) {
        id -> Uuid,
        import_id -> Uuid,
        transaction_date -> Date,
        #[max_length = 512]
        description -> Varchar,
        #[max_length = 128]
        reference -> Nullable<Varchar>,
        amount_zar -> Numeric,
        matched_payment_id -> Nullable<Uuid>,
        created_at -> Timestamp,
        updated_at -> Timestamp,
        matched_journal_id -> Nullable<Uuid>,
        team_id -> Uuid,
        excluded_at -> Nullable<Timestamptz>,
    }
}

diesel::table! {
    bank_imports (id) {
        id -> Uuid,
        #[max_length = 255]
        filename -> Varchar,
        line_count -> Int4,
        created_at -> Timestamp,
        updated_at -> Timestamp,
        account_id -> Uuid,
        team_id -> Uuid,
        closing_balance_zar -> Nullable<Numeric>,
        closing_date -> Nullable<Date>,
    }
}

diesel::table! {
    bank_rules (id) {
        id -> Uuid,
        bank_account_id -> Uuid,
        #[max_length = 128]
        pattern -> Varchar,
        target_account_id -> Uuid,
        is_active -> Bool,
        created_at -> Timestamp,
        updated_at -> Timestamp,
        team_id -> Uuid,
    }
}

diesel::table! {
    bill_attachments (id) {
        id -> Uuid,
        team_id -> Uuid,
        bill_id -> Uuid,
        #[max_length = 512]
        storage_key -> Varchar,
        #[max_length = 255]
        filename -> Varchar,
        #[max_length = 128]
        content_type -> Varchar,
        uploaded_at -> Timestamptz,
        uploaded_by_id -> Nullable<Uuid>,
    }
}

diesel::table! {
    bill_lines (id) {
        id -> Uuid,
        bill_id -> Uuid,
        #[max_length = 512]
        description -> Varchar,
        qty -> Numeric,
        unit_amount -> Numeric,
        amount_foreign -> Numeric,
        sort_order -> Int4,
        team_id -> Uuid,
        #[max_length = 16]
        account_code -> Varchar,
        vat_rate -> Nullable<Numeric>,
        amount_vat -> Numeric,
    }
}

diesel::table! {
    bills (id) {
        id -> Uuid,
        #[max_length = 128]
        bill_number -> Varchar,
        supplier_id -> Uuid,
        #[max_length = 128]
        supplier_ref -> Varchar,
        issue_date -> Date,
        #[max_length = 8]
        currency -> Varchar,
        fx_to_zar -> Numeric,
        amount_foreign -> Numeric,
        amount_zar -> Numeric,
        amount_paid_zar -> Numeric,
        #[max_length = 512]
        pdf_storage_key -> Nullable<Varchar>,
        created_at -> Timestamp,
        updated_at -> Timestamp,
        is_archive -> Bool,
        fx_rate_known -> Bool,
        #[max_length = 32]
        payment_status -> Varchar,
        amount_paid_foreign -> Numeric,
        purchase_order_id -> Nullable<Uuid>,
        team_id -> Uuid,
        cin7_source_payload -> Nullable<Jsonb>,
        due_date -> Nullable<Date>,
        #[max_length = 32]
        approval_status -> Varchar,
        archived_at -> Nullable<Timestamptz>,
        archived_by_id -> Nullable<Uuid>,
        notes -> Nullable<Text>,
        voided_at -> Nullable<Timestamptz>,
        voided_by_id -> Nullable<Uuid>,
    }
}

diesel::table! {
    bin_stock (id) {
        id -> Uuid,
        sku_id -> Uuid,
        bin_id -> Uuid,
        on_hand -> Numeric,
        created_at -> Timestamp,
        updated_at -> Timestamp,
        team_id -> Uuid,
    }
}

diesel::table! {
    books_events (id) {
        id -> Uuid,
        #[max_length = 32]
        document_type -> Varchar,
        document_id -> Uuid,
        #[max_length = 32]
        action -> Varchar,
        actor_user_id -> Nullable<Uuid>,
        #[max_length = 512]
        note -> Nullable<Varchar>,
        created_at -> Timestamp,
        team_id -> Uuid,
    }
}

diesel::table! {
    books_period_events (id) {
        id -> Uuid,
        team_id -> Uuid,
        period_id -> Uuid,
        #[max_length = 32]
        action -> Varchar,
        actor_user_id -> Nullable<Uuid>,
        #[max_length = 512]
        reason -> Nullable<Varchar>,
        created_at -> Nullable<Timestamp>,
    }
}

diesel::table! {
    books_periods (id) {
        id -> Uuid,
        period_from -> Date,
        period_to -> Date,
        #[max_length = 32]
        status -> Varchar,
        locked_at -> Nullable<Timestamp>,
        locked_by_user_id -> Nullable<Uuid>,
        #[max_length = 512]
        reopen_reason -> Nullable<Varchar>,
        created_at -> Timestamp,
        updated_at -> Timestamp,
        team_id -> Uuid,
    }
}

diesel::table! {
    category_account_maps (id) {
        id -> Uuid,
        #[max_length = 64]
        category -> Varchar,
        #[max_length = 16]
        sales_code -> Varchar,
        #[max_length = 16]
        cogs_code -> Varchar,
        #[max_length = 16]
        stock_adj_code -> Varchar,
        #[max_length = 16]
        count_var_code -> Varchar,
        created_at -> Timestamp,
        updated_at -> Timestamp,
        team_id -> Uuid,
    }
}

diesel::table! {
    cin7_import_runs (id) {
        id -> Uuid,
        created_at -> Timestamp,
        updated_at -> Timestamp,
        user_id -> Uuid,
        #[max_length = 255]
        user_email -> Varchar,
        #[max_length = 64]
        file_sha256 -> Varchar,
        #[max_length = 255]
        file_name -> Varchar,
        storage_key -> Nullable<Text>,
        #[max_length = 16]
        mode -> Varchar,
        #[max_length = 16]
        status -> Varchar,
        dry_run_id -> Nullable<Uuid>,
        finished_at -> Nullable<Timestamp>,
        summary -> Jsonb,
        warnings -> Jsonb,
        errors -> Jsonb,
        warning_count -> Int4,
        error_count -> Int4,
        barcode_replacements -> Jsonb,
        active_lock -> Nullable<Bool>,
        team_id -> Uuid,
    }
}

diesel::table! {
    clerk_webhook_events (svix_id) {
        #[max_length = 255]
        svix_id -> Varchar,
        #[max_length = 128]
        event_type -> Varchar,
        created_at -> Timestamp,
        updated_at -> Timestamp,
    }
}

diesel::table! {
    comms_messages (id) {
        id -> Uuid,
        created_at -> Timestamp,
        sent_at -> Nullable<Timestamp>,
        #[max_length = 32]
        channel -> Varchar,
        #[max_length = 32]
        provider -> Varchar,
        #[max_length = 32]
        document_type -> Varchar,
        document_id -> Uuid,
        #[max_length = 255]
        to_address -> Varchar,
        #[max_length = 255]
        from_identity -> Varchar,
        #[max_length = 32]
        status -> Varchar,
        #[max_length = 255]
        provider_message_id -> Nullable<Varchar>,
        #[max_length = 2000]
        error -> Nullable<Varchar>,
        actor_user_id -> Nullable<Uuid>,
        body_preview -> Nullable<Text>,
        team_id -> Uuid,
    }
}

diesel::table! {
    credit_notes (id) {
        id -> Uuid,
        #[max_length = 32]
        credit_note_number -> Varchar,
        invoice_id -> Uuid,
        reason -> Nullable<Text>,
        issue_date -> Date,
        subtotal_ex_vat -> Numeric,
        vat_amount -> Numeric,
        total_inc_vat -> Numeric,
        created_at -> Timestamp,
        updated_at -> Timestamp,
        team_id -> Uuid,
        vat_rate -> Numeric,
    }
}

diesel::table! {
    customer_addresses (id) {
        id -> Uuid,
        created_at -> Timestamp,
        updated_at -> Timestamp,
        customer_id -> Uuid,
        #[max_length = 64]
        natural_key -> Varchar,
        #[max_length = 32]
        address_type -> Nullable<Varchar>,
        is_default -> Bool,
        line1 -> Nullable<Text>,
        line2 -> Nullable<Text>,
        #[max_length = 128]
        city -> Nullable<Varchar>,
        #[max_length = 128]
        state -> Nullable<Varchar>,
        #[max_length = 32]
        postcode -> Nullable<Varchar>,
        #[max_length = 128]
        country -> Nullable<Varchar>,
        team_id -> Uuid,
    }
}

diesel::table! {
    customer_contacts (id) {
        id -> Uuid,
        created_at -> Timestamp,
        updated_at -> Timestamp,
        customer_id -> Uuid,
        #[max_length = 64]
        natural_key -> Varchar,
        #[max_length = 255]
        name -> Nullable<Varchar>,
        #[max_length = 255]
        job_title -> Nullable<Varchar>,
        #[max_length = 64]
        phone -> Nullable<Varchar>,
        #[max_length = 64]
        mobile -> Nullable<Varchar>,
        #[max_length = 64]
        fax -> Nullable<Varchar>,
        #[max_length = 255]
        email -> Nullable<Varchar>,
        #[max_length = 255]
        website -> Nullable<Varchar>,
        comment -> Nullable<Text>,
        is_default -> Bool,
        include_in_emails -> Bool,
        #[max_length = 64]
        marketing_consent -> Nullable<Varchar>,
        team_id -> Uuid,
    }
}

diesel::table! {
    customer_portal_users (id) {
        id -> Uuid,
        created_at -> Timestamp,
        updated_at -> Timestamp,
        customer_id -> Uuid,
        #[max_length = 255]
        email -> Varchar,
        #[max_length = 255]
        password_hash -> Varchar,
        is_disabled -> Bool,
        team_id -> Uuid,
    }
}

diesel::table! {
    customers (id) {
        id -> Uuid,
        #[max_length = 255]
        name -> Varchar,
        #[max_length = 255]
        email -> Nullable<Varchar>,
        #[max_length = 64]
        vat_number -> Nullable<Varchar>,
        billing_address -> Nullable<Text>,
        created_at -> Timestamp,
        updated_at -> Timestamp,
        #[max_length = 32]
        customer_type -> Varchar,
        #[max_length = 64]
        price_tier -> Varchar,
        #[max_length = 32]
        phone -> Nullable<Varchar>,
        credit_limit -> Nullable<Numeric>,
        on_hold -> Bool,
        #[max_length = 512]
        on_hold_reason -> Nullable<Varchar>,
        payment_terms_days -> Nullable<Int4>,
        price_list_id -> Nullable<Uuid>,
        #[max_length = 32]
        phone_national -> Nullable<Varchar>,
        payment_reminders_opt_out -> Bool,
        #[max_length = 32]
        price_classification -> Varchar,
        team_id -> Uuid,
        is_archived -> Bool,
    }
}

diesel::table! {
    deliveries (id) {
        id -> Uuid,
        delivery_number -> Text,
        #[max_length = 32]
        source_type -> Varchar,
        invoice_id -> Nullable<Uuid>,
        layby_id -> Nullable<Uuid>,
        location_id -> Uuid,
        #[max_length = 32]
        status -> Varchar,
        delivery_date -> Nullable<Date>,
        notes -> Nullable<Text>,
        created_by_user_id -> Uuid,
        created_at -> Timestamp,
        updated_at -> Timestamp,
        sales_order_id -> Nullable<Uuid>,
        carton_count -> Nullable<Int4>,
        loaded_at -> Nullable<Timestamp>,
        tracking_number -> Nullable<Text>,
        carrier -> Nullable<Text>,
        team_id -> Uuid,
    }
}

diesel::table! {
    delivery_lines (id) {
        id -> Uuid,
        delivery_id -> Uuid,
        sku_id -> Nullable<Uuid>,
        description -> Text,
        qty -> Int4,
        sort_order -> Int4,
        created_at -> Timestamp,
        updated_at -> Timestamp,
        team_id -> Uuid,
    }
}

diesel::table! {
    document_sequences (id) {
        id -> Uuid,
        team_id -> Uuid,
        #[max_length = 32]
        doc_type -> Varchar,
        #[max_length = 16]
        prefix -> Varchar,
        padding -> Int4,
        next_value -> Int8,
        created_at -> Timestamp,
        updated_at -> Timestamp,
    }
}

diesel::table! {
    held_sale_operations (id) {
        id -> Uuid,
        team_id -> Uuid,
        location_id -> Uuid,
        actor_id -> Uuid,
        operation_id -> Uuid,
        #[max_length = 12]
        action -> Varchar,
        #[max_length = 64]
        request_hash -> Varchar,
        held_sale_id -> Uuid,
        held_current_id -> Nullable<Uuid>,
        expires_at -> Timestamptz,
    }
}

diesel::table! {
    held_sales (id) {
        id -> Uuid,
        team_id -> Uuid,
        location_id -> Uuid,
        customer_id -> Nullable<Uuid>,
        #[max_length = 255]
        customer_name -> Varchar,
        #[max_length = 255]
        held_by_name -> Varchar,
        held_at -> Timestamptz,
        version -> Int4,
        #[max_length = 500]
        note -> Nullable<Varchar>,
        estimated_total_inc_vat -> Nullable<Numeric>,
        pick_id -> Nullable<Uuid>,
        linked_pick_ids -> Jsonb,
        lines -> Jsonb,
        expires_at -> Timestamptz,
        note_printed -> Nullable<Text>,
        note_internal -> Nullable<Text>,
        sales_staff_id -> Nullable<Uuid>,
        quote_id -> Nullable<Uuid>,
    }
}

diesel::table! {
    home_layouts (id) {
        id -> Uuid,
        team_id -> Uuid,
        user_id -> Uuid,
        widgets -> Nullable<Jsonb>,
        running_low -> Jsonb,
        created_at -> Timestamp,
        updated_at -> Timestamp,
    }
}

diesel::table! {
    invoice_lines (id) {
        id -> Uuid,
        invoice_id -> Uuid,
        #[max_length = 512]
        description -> Varchar,
        qty -> Int4,
        unit_ex_vat -> Numeric,
        ex_vat -> Numeric,
        inc_vat -> Numeric,
        vat_amount -> Numeric,
        sort_order -> Int4,
        sku_id -> Nullable<Uuid>,
        price_warning -> Nullable<Text>,
        team_id -> Uuid,
        till_no_stock_required -> Bool,
        exclude_from_commission -> Bool,
        unit_cost_zar -> Nullable<Numeric>,
        discount_percent -> Nullable<Numeric>,
        kit_fulfillment -> Nullable<Jsonb>,
    }
}

diesel::table! {
    journal_entries (id) {
        id -> Uuid,
        #[max_length = 32]
        document_type -> Varchar,
        document_id -> Uuid,
        #[max_length = 512]
        memo -> Nullable<Varchar>,
        created_at -> Timestamp,
        #[max_length = 32]
        status -> Varchar,
        entry_date -> Date,
        #[max_length = 64]
        source -> Nullable<Varchar>,
        #[max_length = 32]
        journal_number -> Nullable<Varchar>,
        voided_by_id -> Nullable<Uuid>,
        team_id -> Uuid,
    }
}

diesel::table! {
    journal_lines (id) {
        id -> Uuid,
        entry_id -> Uuid,
        account_id -> Uuid,
        debit_zar -> Numeric,
        credit_zar -> Numeric,
        team_id -> Uuid,
    }
}

diesel::table! {
    landing_bills (id) {
        id -> Uuid,
        po_id -> Uuid,
        #[max_length = 32]
        kind -> Varchar,
        #[max_length = 64]
        invoice_number -> Varchar,
        amount -> Numeric,
        #[max_length = 3]
        currency -> Varchar,
        pdf_storage_key -> Varchar,
        created_at -> Timestamp,
        updated_at -> Timestamp,
        team_id -> Uuid,
    }
}

diesel::table! {
    layby_lines (id) {
        id -> Uuid,
        layby_id -> Uuid,
        sku_id -> Uuid,
        qty -> Int4,
        unit_ex_vat -> Numeric,
        created_at -> Timestamp,
        updated_at -> Timestamp,
        team_id -> Uuid,
        hold_unit_cost_zar -> Nullable<Numeric>,
        kit_hold -> Nullable<Jsonb>,
    }
}

diesel::table! {
    layby_payments (id) {
        id -> Uuid,
        layby_id -> Uuid,
        amount -> Numeric,
        tender -> Text,
        paid_on -> Date,
        created_at -> Timestamp,
        updated_at -> Timestamp,
        team_id -> Uuid,
    }
}

diesel::table! {
    laybys (id) {
        id -> Uuid,
        layby_number -> Text,
        customer_id -> Uuid,
        location_id -> Uuid,
        invoice_id -> Nullable<Uuid>,
        due_date -> Date,
        hold_stock -> Bool,
        #[max_length = 32]
        status -> Varchar,
        subtotal_ex_vat -> Numeric,
        vat_amount -> Numeric,
        total_inc_vat -> Numeric,
        amount_paid -> Numeric,
        notes -> Nullable<Text>,
        created_by_user_id -> Uuid,
        created_at -> Timestamp,
        updated_at -> Timestamp,
        team_id -> Uuid,
        vat_rate -> Numeric,
    }
}

diesel::table! {
    location_bins (id) {
        id -> Uuid,
        location_id -> Uuid,
        #[max_length = 32]
        code -> Varchar,
        #[max_length = 8]
        row_code -> Varchar,
        bay -> Int4,
        level -> Int4,
        is_default -> Bool,
        is_archived -> Bool,
        archived_at -> Nullable<Timestamp>,
        created_at -> Timestamp,
        updated_at -> Timestamp,
        team_id -> Uuid,
    }
}

diesel::table! {
    location_stock (id) {
        id -> Uuid,
        sku_id -> Uuid,
        location_id -> Uuid,
        on_hand -> Numeric,
        unit_cost_zar -> Nullable<Numeric>,
        created_at -> Timestamp,
        updated_at -> Timestamp,
        team_id -> Uuid,
    }
}

diesel::table! {
    locations (id) {
        id -> Uuid,
        #[max_length = 255]
        name -> Varchar,
        #[sql_name = "type"]
        #[max_length = 32]
        type_ -> Varchar,
        is_archived -> Bool,
        archived_at -> Nullable<Timestamp>,
        created_at -> Timestamp,
        updated_at -> Timestamp,
        team_id -> Uuid,
    }
}

diesel::table! {
    materials (id) {
        id -> Uuid,
        team_id -> Uuid,
        #[max_length = 64]
        name -> Varchar,
        #[max_length = 16]
        family -> Varchar,
        is_archived -> Bool,
        archived_at -> Nullable<Timestamp>,
        created_at -> Timestamp,
        updated_at -> Timestamp,
    }
}

diesel::table! {
    mcp_action_activity (id) {
        id -> Uuid,
        team_id -> Uuid,
        user_id -> Uuid,
        token_id -> Uuid,
        #[max_length = 80]
        token_name -> Varchar,
        #[max_length = 32]
        action -> Varchar,
        #[max_length = 80]
        action_name -> Nullable<Varchar>,
        operation_id -> Nullable<Uuid>,
        #[max_length = 12]
        source -> Varchar,
        #[max_length = 12]
        result -> Varchar,
        occurred_at -> Timestamptz,
    }
}

diesel::table! {
    mcp_operations (id) {
        id -> Uuid,
        team_id -> Uuid,
        user_id -> Uuid,
        token_id -> Uuid,
        token_version -> Int4,
        request_id -> Uuid,
        #[max_length = 80]
        action_name -> Varchar,
        arguments -> Jsonb,
        preview -> Nullable<Jsonb>,
        result -> Nullable<Jsonb>,
        created_at -> Timestamptz,
        expires_at -> Nullable<Timestamptz>,
        completed_at -> Nullable<Timestamptz>,
        confirmed_by -> Nullable<Uuid>,
    }
}

diesel::table! {
    mcp_token_activity (id) {
        id -> Uuid,
        team_id -> Uuid,
        user_id -> Uuid,
        token_id -> Uuid,
        #[max_length = 80]
        token_name -> Varchar,
        #[max_length = 32]
        action -> Varchar,
        #[max_length = 12]
        source -> Varchar,
        #[max_length = 12]
        result -> Varchar,
        occurred_at -> Timestamptz,
    }
}

diesel::table! {
    mcp_tokens (id) {
        id -> Uuid,
        user_id -> Uuid,
        team_id -> Uuid,
        #[max_length = 80]
        name -> Varchar,
        #[max_length = 64]
        digest -> Nullable<Varchar>,
        #[max_length = 4]
        suffix -> Varchar,
        version -> Int4,
        created_at -> Timestamptz,
        expires_at -> Timestamptz,
        last_used_at -> Nullable<Timestamptz>,
        revoked_at -> Nullable<Timestamptz>,
    }
}

diesel::table! {
    memberships (id) {
        id -> Uuid,
        user_id -> Uuid,
        team_id -> Uuid,
        #[max_length = 32]
        role -> Varchar,
        #[max_length = 32]
        permission_source -> Varchar,
        is_disabled -> Bool,
        is_legacy_home -> Bool,
        default_location_id -> Nullable<Uuid>,
        created_at -> Timestamp,
        updated_at -> Timestamp,
    }
}

diesel::table! {
    ops_commerce_acknowledgements (id) {
        id -> Uuid,
        created_at -> Timestamp,
        updated_at -> Timestamp,
        #[max_length = 255]
        commitment_id -> Varchar,
        source_sku_id -> Uuid,
        quantity -> Int4,
        team_id -> Uuid,
    }
}

diesel::table! {
    ops_commerce_fulfillment_events (id) {
        id -> Uuid,
        created_at -> Timestamp,
        updated_at -> Timestamp,
        company_id -> Uuid,
        handoff_id -> Uuid,
        #[max_length = 255]
        external_order_id -> Varchar,
        revision -> Int4,
        #[max_length = 16]
        fulfillment_type -> Varchar,
        #[max_length = 32]
        status -> Varchar,
        fulfillment_promise -> Nullable<Jsonb>,
        occurred_at -> Timestamp,
        acknowledged_at -> Nullable<Timestamp>,
        team_id -> Uuid,
    }
}

diesel::table! {
    ops_commerce_orders (id) {
        id -> Uuid,
        created_at -> Timestamp,
        updated_at -> Timestamp,
        company_id -> Uuid,
        #[max_length = 32]
        channel -> Varchar,
        #[max_length = 255]
        external_order_id -> Varchar,
        #[max_length = 255]
        external_payment_id -> Varchar,
        #[max_length = 64]
        gateway_provider -> Varchar,
        #[max_length = 255]
        gateway_reference -> Varchar,
        #[max_length = 3]
        currency_code -> Varchar,
        captured_amount_minor -> Int4,
        #[max_length = 64]
        payload_sha256 -> Varchar,
        payload -> Jsonb,
        #[max_length = 255]
        correlation_id -> Varchar,
        #[max_length = 32]
        status -> Varchar,
        #[max_length = 64]
        failure_code -> Nullable<Varchar>,
        attempt_count -> Int4,
        last_attempt_at -> Nullable<Timestamp>,
        imported_at -> Nullable<Timestamp>,
        sales_order_id -> Uuid,
        payment_journal_id -> Uuid,
        #[max_length = 32]
        fulfillment_status -> Varchar,
        fulfillment_revision -> Int4,
        cancelled_at -> Nullable<Timestamp>,
        team_id -> Uuid,
    }
}

diesel::table! {
    ops_commerce_refund_events (id) {
        id -> Uuid,
        created_at -> Timestamp,
        updated_at -> Timestamp,
        company_id -> Uuid,
        handoff_id -> Nullable<Uuid>,
        refund_id -> Nullable<Uuid>,
        #[max_length = 128]
        provider_refund_id -> Varchar,
        #[max_length = 260]
        event_key -> Varchar,
        #[max_length = 200]
        webhook_id -> Nullable<Varchar>,
        #[max_length = 128]
        referenced_capture_id -> Varchar,
        amount_minor -> Int4,
        #[max_length = 3]
        currency_code -> Varchar,
        #[max_length = 32]
        result_code -> Varchar,
        #[max_length = 24]
        outcome -> Varchar,
        #[max_length = 64]
        canonical_sha256 -> Varchar,
        #[max_length = 64]
        resolution_code -> Nullable<Varchar>,
        provider_event_at -> Timestamp,
        signature_verified -> Bool,
        financial_journal_id -> Nullable<Uuid>,
        received_at -> Timestamp,
        team_id -> Uuid,
    }
}

diesel::table! {
    ops_commerce_refunds (id) {
        id -> Uuid,
        created_at -> Timestamp,
        updated_at -> Timestamp,
        company_id -> Uuid,
        handoff_id -> Uuid,
        sales_order_id -> Uuid,
        requested_by_user_id -> Nullable<Uuid>,
        #[max_length = 16]
        request_origin -> Varchar,
        #[max_length = 64]
        idempotency_key -> Varchar,
        amount_minor -> Int4,
        provider_amount_minor -> Nullable<Int4>,
        #[max_length = 3]
        currency_code -> Varchar,
        allocation -> Jsonb,
        selected_lines -> Jsonb,
        cancel_order -> Bool,
        #[max_length = 24]
        status -> Varchar,
        #[max_length = 16]
        provider_outcome -> Nullable<Varchar>,
        #[max_length = 128]
        provider_refund_id -> Nullable<Varchar>,
        #[max_length = 32]
        provider_result_code -> Nullable<Varchar>,
        #[max_length = 64]
        failure_code -> Nullable<Varchar>,
        signature_verified -> Bool,
        sales_order_balance_adjusted -> Bool,
        financial_journal_id -> Nullable<Uuid>,
        completed_at -> Nullable<Timestamp>,
        team_id -> Uuid,
    }
}

diesel::table! {
    password_reset_tokens (id) {
        id -> Uuid,
        user_id -> Uuid,
        #[max_length = 64]
        token_hash -> Varchar,
        expires_at -> Timestamp,
        used_at -> Nullable<Timestamp>,
        created_at -> Timestamp,
    }
}

diesel::table! {
    payment_allocations (id) {
        id -> Uuid,
        team_id -> Uuid,
        payment_id -> Uuid,
        invoice_id -> Nullable<Uuid>,
        bill_id -> Nullable<Uuid>,
        amount -> Numeric,
        amount_zar -> Numeric,
        cleared_zar -> Numeric,
        applied_on -> Nullable<Date>,
        reversed_at -> Nullable<Timestamptz>,
    }
}

diesel::table! {
    payment_reminder_sends (id) {
        id -> Uuid,
        created_at -> Timestamp,
        updated_at -> Timestamp,
        invoice_id -> Uuid,
        offset_days -> Int4,
        #[max_length = 16]
        status -> Varchar,
        sent_at -> Nullable<Timestamp>,
        comms_message_id -> Nullable<Uuid>,
        amount_owing -> Numeric,
        error -> Nullable<Text>,
        actor_user_id -> Nullable<Uuid>,
        team_id -> Uuid,
    }
}

diesel::table! {
    payment_terms (id) {
        id -> Uuid,
        created_at -> Timestamp,
        updated_at -> Timestamp,
        #[max_length = 255]
        name -> Varchar,
        days -> Int4,
        #[max_length = 32]
        method -> Varchar,
        due_next_month -> Bool,
        is_active -> Bool,
        is_default -> Bool,
        team_id -> Uuid,
    }
}

diesel::table! {
    payments (id) {
        id -> Uuid,
        #[max_length = 32]
        payment_number -> Varchar,
        #[max_length = 8]
        direction -> Varchar,
        invoice_id -> Nullable<Uuid>,
        bill_id -> Nullable<Uuid>,
        amount -> Numeric,
        #[max_length = 8]
        currency -> Varchar,
        fx_to_zar -> Numeric,
        amount_zar -> Numeric,
        fx_gain_loss_zar -> Numeric,
        paid_on -> Date,
        created_at -> Timestamp,
        updated_at -> Timestamp,
        is_reconciled -> Bool,
        reconciled_at -> Nullable<Timestamp>,
        #[max_length = 8]
        tender -> Nullable<Varchar>,
        team_id -> Uuid,
        reference -> Nullable<Text>,
        voided_at -> Nullable<Timestamptz>,
        voided_by_id -> Nullable<Uuid>,
        void_reason -> Nullable<Text>,
        #[max_length = 16]
        bank_account_code -> Nullable<Varchar>,
        customer_id -> Nullable<Uuid>,
        supplier_id -> Nullable<Uuid>,
    }
}

diesel::table! {
    pick_allocations (id) {
        id -> Uuid,
        pick_line_id -> Uuid,
        location_id -> Uuid,
        qty -> Int4,
        created_at -> Timestamp,
        updated_at -> Timestamp,
        team_id -> Uuid,
    }
}

diesel::table! {
    pick_lines (id) {
        id -> Uuid,
        pick_id -> Uuid,
        sku_id -> Uuid,
        qty_needed -> Int4,
        created_at -> Timestamp,
        updated_at -> Timestamp,
        team_id -> Uuid,
    }
}

diesel::table! {
    picks (id) {
        id -> Uuid,
        number -> Text,
        #[max_length = 32]
        source_type -> Varchar,
        source_id -> Nullable<Uuid>,
        kit_sku_id -> Nullable<Uuid>,
        kit_qty -> Nullable<Int4>,
        #[max_length = 32]
        status -> Varchar,
        staging_location_id -> Nullable<Uuid>,
        customer_id -> Nullable<Uuid>,
        invoice_id -> Nullable<Uuid>,
        created_at -> Timestamp,
        updated_at -> Timestamp,
        sales_order_line_id -> Nullable<Uuid>,
        team_id -> Uuid,
    }
}

diesel::table! {
    po_lines (id) {
        id -> Uuid,
        po_id -> Uuid,
        sku_id -> Nullable<Uuid>,
        qty -> Numeric,
        factory_unit_amount -> Nullable<Numeric>,
        unit_cost_zar -> Nullable<Numeric>,
        created_at -> Timestamp,
        updated_at -> Timestamp,
        #[max_length = 128]
        supplier_code -> Nullable<Varchar>,
        #[max_length = 512]
        description -> Nullable<Varchar>,
        notes -> Nullable<Text>,
        team_id -> Uuid,
    }
}

diesel::table! {
    portal_access (id) {
        id -> Uuid,
        created_at -> Timestamp,
        updated_at -> Timestamp,
        #[max_length = 255]
        clerk_user_id -> Varchar,
        organisation_id -> Uuid,
        portal_user_id -> Uuid,
        customer_id -> Uuid,
        #[max_length = 255]
        customer_name -> Varchar,
        #[max_length = 320]
        email -> Varchar,
        revoked_at -> Nullable<Timestamp>,
    }
}

diesel::table! {
    portal_invitations (id) {
        id -> Uuid,
        created_at -> Timestamp,
        updated_at -> Timestamp,
        organisation_id -> Uuid,
        customer_id -> Uuid,
        #[max_length = 320]
        email -> Varchar,
        #[max_length = 64]
        token_hash -> Varchar,
        expires_at -> Timestamp,
        invited_by_user_id -> Uuid,
        used_at -> Nullable<Timestamp>,
        #[max_length = 255]
        accepted_by_clerk_user_id -> Nullable<Varchar>,
        revoked_at -> Nullable<Timestamp>,
    }
}

diesel::table! {
    price_list_items (id) {
        id -> Uuid,
        price_list_id -> Uuid,
        sku_id -> Uuid,
        unit_ex_vat -> Numeric,
        created_at -> Timestamp,
        updated_at -> Timestamp,
        team_id -> Uuid,
    }
}

diesel::table! {
    price_lists (id) {
        id -> Uuid,
        name -> Text,
        created_at -> Timestamp,
        updated_at -> Timestamp,
        team_id -> Uuid,
        is_archived -> Bool,
        till_require_listed_price -> Bool,
    }
}

diesel::table! {
    product_group_variants (id) {
        id -> Uuid,
        created_at -> Timestamp,
        updated_at -> Timestamp,
        product_group_id -> Uuid,
        source_sku_id -> Uuid,
        options -> Jsonb,
        #[max_length = 2048]
        option_signature -> Varchar,
        team_id -> Uuid,
    }
}

diesel::table! {
    product_groups (id) {
        id -> Uuid,
        created_at -> Timestamp,
        updated_at -> Timestamp,
        #[max_length = 255]
        title -> Varchar,
        options -> Jsonb,
        storefront_published -> Bool,
        team_id -> Uuid,
    }
}

diesel::table! {
    proformas (id) {
        id -> Uuid,
        supplier_id -> Uuid,
        #[max_length = 64]
        invoice_number -> Varchar,
        invoice_date -> Date,
        #[max_length = 3]
        currency -> Varchar,
        pdf_storage_key -> Varchar,
        created_at -> Timestamp,
        updated_at -> Timestamp,
        team_id -> Uuid,
        is_archived -> Bool,
    }
}

diesel::table! {
    purchase_orders (id) {
        id -> Uuid,
        #[max_length = 32]
        po_number -> Varchar,
        supplier_id -> Uuid,
        proforma_id -> Nullable<Uuid>,
        #[max_length = 32]
        status -> Varchar,
        fx_to_zar -> Nullable<Numeric>,
        received_location_id -> Nullable<Uuid>,
        created_at -> Timestamp,
        updated_at -> Timestamp,
        ordered_at -> Nullable<Timestamptz>,
        on_water_at -> Nullable<Timestamptz>,
        landed_at -> Nullable<Timestamptz>,
        received_at -> Nullable<Timestamptz>,
        is_archive -> Bool,
        intake_snapshot -> Nullable<Jsonb>,
        #[max_length = 128]
        supplier_ref -> Nullable<Varchar>,
        notes -> Nullable<Text>,
        team_id -> Uuid,
        cin7_source_payload -> Nullable<Jsonb>,
    }
}

diesel::table! {
    quote_lines (id) {
        id -> Uuid,
        created_at -> Timestamp,
        updated_at -> Timestamp,
        quote_id -> Uuid,
        sku_id -> Uuid,
        qty -> Int4,
        unit_ex_vat -> Numeric,
        description -> Text,
        notes -> Nullable<Text>,
        discount_percent -> Numeric,
        price_warning -> Nullable<Text>,
        team_id -> Uuid,
    }
}

diesel::table! {
    quotes (id) {
        id -> Uuid,
        created_at -> Timestamp,
        updated_at -> Timestamp,
        quote_number -> Text,
        customer_id -> Uuid,
        #[max_length = 32]
        status -> Varchar,
        subtotal_ex_vat -> Numeric,
        vat_amount -> Numeric,
        total_inc_vat -> Numeric,
        notes -> Nullable<Text>,
        created_by_user_id -> Uuid,
        prices_include_vat -> Bool,
        team_id -> Uuid,
        sales_staff_id -> Nullable<Uuid>,
        valid_until -> Nullable<Date>,
        internal_note -> Nullable<Text>,
        converted_invoice_id -> Nullable<Uuid>,
        vat_rate -> Numeric,
    }
}

diesel::table! {
    record_workspace_batches (id) {
        id -> Uuid,
        created_at -> Timestamp,
        updated_at -> Timestamp,
        team_id -> Uuid,
        actor_user_id -> Uuid,
        request_id -> Uuid,
        #[max_length = 64]
        resource -> Varchar,
        #[max_length = 32]
        action -> Varchar,
        #[max_length = 64]
        payload_hash -> Varchar,
        selection -> Jsonb,
        result -> Jsonb,
    }
}

diesel::table! {
    release_migration_receipts (source_commit) {
        #[max_length = 40]
        source_commit -> Varchar,
        #[max_length = 64]
        schema_revision -> Varchar,
        #[max_length = 64]
        policy_sha256 -> Varchar,
        #[max_length = 64]
        from_revision -> Nullable<Varchar>,
        completed_at -> Timestamp,
    }
}

diesel::table! {
    repeating_invoice_lines (id) {
        id -> Uuid,
        schedule_id -> Uuid,
        #[max_length = 512]
        description -> Varchar,
        qty -> Int4,
        unit_ex_vat -> Numeric,
        sort_order -> Int4,
        team_id -> Uuid,
    }
}

diesel::table! {
    repeating_invoices (id) {
        id -> Uuid,
        customer_id -> Uuid,
        #[max_length = 255]
        name -> Nullable<Varchar>,
        day_of_month -> Int4,
        next_date -> Date,
        is_active -> Bool,
        created_by -> Nullable<Uuid>,
        created_at -> Timestamp,
        updated_at -> Timestamp,
        team_id -> Uuid,
        end_date -> Nullable<Date>,
        has_issued -> Nullable<Bool>,
    }
}

diesel::table! {
    role_permissions (role_id, key) {
        role_id -> Uuid,
        #[max_length = 64]
        key -> Varchar,
        team_id -> Uuid,
    }
}

diesel::table! {
    roles (id) {
        id -> Uuid,
        #[max_length = 32]
        slug -> Varchar,
        #[max_length = 255]
        name -> Varchar,
        is_system -> Bool,
        is_owner_preset -> Bool,
        created_at -> Timestamp,
        updated_at -> Timestamp,
        team_id -> Uuid,
    }
}

diesel::table! {
    sales_order_lines (id) {
        id -> Uuid,
        created_at -> Timestamp,
        updated_at -> Timestamp,
        sales_order_id -> Uuid,
        sku_id -> Uuid,
        qty -> Int4,
        unit_ex_vat -> Numeric,
        description -> Text,
        notes -> Nullable<Text>,
        held_qty -> Int4,
        hold_location_id -> Nullable<Uuid>,
        hold_unit_cost_zar -> Nullable<Numeric>,
        fulfillment_promise -> Nullable<Jsonb>,
        price_warning -> Nullable<Text>,
        team_id -> Uuid,
        discount_percent -> Nullable<Numeric>,
        kit_hold -> Nullable<Jsonb>,
    }
}

diesel::table! {
    sales_order_payments (id) {
        id -> Uuid,
        created_at -> Timestamp,
        updated_at -> Timestamp,
        sales_order_id -> Uuid,
        amount -> Numeric,
        tender -> Text,
        paid_on -> Date,
        team_id -> Uuid,
    }
}

diesel::table! {
    sales_orders (id) {
        id -> Uuid,
        created_at -> Timestamp,
        updated_at -> Timestamp,
        so_number -> Text,
        customer_id -> Uuid,
        quote_id -> Nullable<Uuid>,
        location_id -> Nullable<Uuid>,
        invoice_id -> Nullable<Uuid>,
        hold_stock -> Bool,
        awaiting_stock -> Bool,
        #[max_length = 32]
        status -> Varchar,
        subtotal_ex_vat -> Numeric,
        vat_amount -> Numeric,
        total_inc_vat -> Numeric,
        amount_paid -> Numeric,
        notes -> Nullable<Text>,
        created_by_user_id -> Nullable<Uuid>,
        fulfillment_promise -> Nullable<Jsonb>,
        is_archive -> Bool,
        prices_include_vat -> Bool,
        team_id -> Uuid,
        cin7_source_payload -> Nullable<Jsonb>,
        vat_rate -> Numeric,
    }
}

diesel::table! {
    sales_staff (id) {
        id -> Uuid,
        team_id -> Uuid,
        #[max_length = 120]
        name -> Varchar,
        #[max_length = 32]
        short_name -> Nullable<Varchar>,
        commission_rate -> Numeric,
        is_active -> Bool,
        created_at -> Timestamp,
        updated_at -> Timestamp,
    }
}

diesel::table! {
    sku_bom_lines (id) {
        id -> Uuid,
        parent_sku_id -> Uuid,
        component_sku_id -> Uuid,
        qty -> Numeric,
        created_at -> Timestamp,
        updated_at -> Timestamp,
        team_id -> Uuid,
    }
}

diesel::table! {
    sku_categories (id) {
        id -> Uuid,
        team_id -> Uuid,
        #[max_length = 64]
        name -> Varchar,
        parent_id -> Nullable<Uuid>,
        #[max_length = 64]
        shop_category -> Nullable<Varchar>,
        is_archived -> Bool,
        archived_at -> Nullable<Timestamp>,
        created_at -> Timestamp,
        updated_at -> Timestamp,
    }
}

diesel::table! {
    sku_materials (id) {
        id -> Uuid,
        team_id -> Uuid,
        sku_id -> Uuid,
        material_id -> Uuid,
        position -> Int2,
        created_at -> Timestamp,
        updated_at -> Timestamp,
    }
}

diesel::table! {
    sku_stock (id) {
        id -> Uuid,
        sku_id -> Uuid,
        on_order -> Numeric,
        created_at -> Timestamp,
        updated_at -> Timestamp,
        team_id -> Uuid,
    }
}

diesel::table! {
    sku_supplier_prices (id) {
        id -> Uuid,
        created_at -> Timestamp,
        updated_at -> Timestamp,
        sku_id -> Uuid,
        supplier_id -> Uuid,
        #[max_length = 128]
        supplier_sku -> Nullable<Varchar>,
        latest_price -> Nullable<Numeric>,
        fixed_price -> Nullable<Numeric>,
        team_id -> Uuid,
        min_order_qty -> Nullable<Int4>,
        pack_multiple -> Nullable<Int4>,
    }
}

diesel::table! {
    skus (id) {
        id -> Uuid,
        #[max_length = 64]
        our_ref -> Varchar,
        #[max_length = 64]
        our_barcode -> Varchar,
        #[max_length = 255]
        name -> Varchar,
        #[max_length = 255]
        design -> Varchar,
        #[max_length = 255]
        fabric -> Varchar,
        #[max_length = 128]
        supplier_ref -> Nullable<Varchar>,
        photo_storage_key -> Nullable<Varchar>,
        created_at -> Timestamp,
        updated_at -> Timestamp,
        wholesale_ex_vat -> Nullable<Numeric>,
        retail_ex_vat -> Nullable<Numeric>,
        #[max_length = 64]
        category -> Nullable<Varchar>,
        preferred_supplier_id -> Nullable<Uuid>,
        lead_time_days -> Nullable<Int4>,
        reorder_min -> Nullable<Int4>,
        carton_count -> Int4,
        storefront_published -> Bool,
        made_to_order_capacity -> Nullable<Int4>,
        made_to_order_lead_time_min_days -> Nullable<Int4>,
        made_to_order_lead_time_max_days -> Nullable<Int4>,
        made_to_order_expires_at -> Nullable<Timestamptz>,
        made_to_order_offer_id -> Nullable<Uuid>,
        stockist_ex_vat -> Nullable<Numeric>,
        decorator_ex_vat -> Nullable<Numeric>,
        team_id -> Uuid,
        is_sellable -> Bool,
        is_archived -> Bool,
        archived_at -> Nullable<Timestamp>,
        archived_by_id -> Nullable<Uuid>,
        till_no_stock_required -> Bool,
        exclude_from_commission -> Bool,
        storefront_hidden -> Bool,
        width_cm -> Nullable<Numeric>,
        depth_cm -> Nullable<Numeric>,
        height_cm -> Nullable<Numeric>,
        diameter_cm -> Nullable<Numeric>,
        notes -> Nullable<Text>,
        piece_count -> Nullable<Int4>,
        gallery_photo_keys -> Nullable<Array<Nullable<Text>>>,
        storefront_catalogue_selected -> Bool,
        setting_photo_storage_key -> Nullable<Varchar>,
        detail_photo_storage_key -> Nullable<Varchar>,
        #[max_length = 7]
        swatch_hex -> Nullable<Varchar>,
        second_detail_photo_storage_key -> Nullable<Varchar>,
        category_id -> Nullable<Uuid>,
        subcategory_id -> Nullable<Uuid>,
        #[max_length = 64]
        colour_name -> Nullable<Varchar>,
        main_material_id -> Nullable<Uuid>,
        sell_multiple -> Int4,
        min_sell_qty -> Int4,
        order_up_to -> Nullable<Int4>,
        do_not_reorder -> Bool,
    }
}

diesel::table! {
    stock_adjustment_lines (id) {
        id -> Uuid,
        adjustment_id -> Uuid,
        sku_id -> Uuid,
        qty_delta -> Numeric,
        unit_cost_zar -> Nullable<Numeric>,
        created_at -> Timestamp,
        updated_at -> Timestamp,
        team_id -> Uuid,
    }
}

diesel::table! {
    stock_adjustments (id) {
        id -> Uuid,
        location_id -> Uuid,
        #[max_length = 32]
        reason -> Varchar,
        notes -> Nullable<Text>,
        #[max_length = 32]
        status -> Varchar,
        created_by_user_id -> Uuid,
        created_at -> Timestamp,
        updated_at -> Timestamp,
        team_id -> Uuid,
    }
}

diesel::table! {
    stock_reservation_changes (team_id, sku_id) {
        team_id -> Uuid,
        sku_id -> Uuid,
        changed_at -> Timestamptz,
    }
}

diesel::table! {
    stock_reservations (id) {
        id -> Uuid,
        team_id -> Uuid,
        sku_id -> Uuid,
        qty -> Int4,
        #[max_length = 16]
        holder_kind -> Varchar,
        holder_id -> Uuid,
        location_id -> Uuid,
        expires_at -> Nullable<Timestamptz>,
        created_at -> Timestamptz,
    }
}

diesel::table! {
    stock_return_lines (id) {
        id -> Uuid,
        return_id -> Uuid,
        invoice_line_id -> Uuid,
        sku_id -> Nullable<Uuid>,
        qty -> Int4,
        created_at -> Timestamp,
        updated_at -> Timestamp,
        team_id -> Uuid,
    }
}

diesel::table! {
    stock_returns (id) {
        id -> Uuid,
        return_number -> Text,
        invoice_id -> Uuid,
        location_id -> Uuid,
        credit_note_id -> Nullable<Uuid>,
        #[max_length = 32]
        reason -> Varchar,
        #[max_length = 32]
        disposition -> Varchar,
        #[max_length = 32]
        status -> Varchar,
        notes -> Nullable<Text>,
        created_by_user_id -> Uuid,
        created_at -> Timestamp,
        updated_at -> Timestamp,
        team_id -> Uuid,
    }
}

diesel::table! {
    stocktake_lines (id) {
        id -> Uuid,
        stocktake_id -> Uuid,
        sku_id -> Uuid,
        expected_qty -> Numeric,
        counted_qty -> Nullable<Numeric>,
        created_at -> Timestamp,
        updated_at -> Timestamp,
        team_id -> Uuid,
    }
}

diesel::table! {
    stocktakes (id) {
        id -> Uuid,
        location_id -> Uuid,
        #[max_length = 32]
        status -> Varchar,
        started_at -> Timestamp,
        completed_at -> Nullable<Timestamp>,
        created_by_user_id -> Uuid,
        created_at -> Timestamp,
        updated_at -> Timestamp,
        #[max_length = 64]
        category -> Nullable<Varchar>,
        team_id -> Uuid,
    }
}

diesel::table! {
    storefront_catalogue_events (team_id) {
        team_id -> Uuid,
        event_id -> Uuid,
        source_transaction -> Text,
    }
}

diesel::table! {
    storefront_stock_request_reports (id) {
        id -> Uuid,
        team_id -> Uuid,
        received_at -> Timestamptz,
        items -> Jsonb,
    }
}

diesel::table! {
    supplier_addresses (id) {
        id -> Uuid,
        created_at -> Timestamp,
        updated_at -> Timestamp,
        supplier_id -> Uuid,
        #[max_length = 64]
        natural_key -> Varchar,
        #[max_length = 32]
        address_type -> Nullable<Varchar>,
        is_default -> Bool,
        line1 -> Nullable<Text>,
        line2 -> Nullable<Text>,
        #[max_length = 128]
        city -> Nullable<Varchar>,
        #[max_length = 128]
        state -> Nullable<Varchar>,
        #[max_length = 32]
        postcode -> Nullable<Varchar>,
        #[max_length = 128]
        country -> Nullable<Varchar>,
        team_id -> Uuid,
    }
}

diesel::table! {
    supplier_contacts (id) {
        id -> Uuid,
        created_at -> Timestamp,
        updated_at -> Timestamp,
        supplier_id -> Uuid,
        #[max_length = 64]
        natural_key -> Varchar,
        #[max_length = 255]
        name -> Nullable<Varchar>,
        #[max_length = 255]
        job_title -> Nullable<Varchar>,
        #[max_length = 64]
        phone -> Nullable<Varchar>,
        #[max_length = 64]
        mobile -> Nullable<Varchar>,
        #[max_length = 64]
        fax -> Nullable<Varchar>,
        #[max_length = 255]
        email -> Nullable<Varchar>,
        #[max_length = 255]
        website -> Nullable<Varchar>,
        comment -> Nullable<Text>,
        is_default -> Bool,
        include_in_emails -> Bool,
        team_id -> Uuid,
    }
}

diesel::table! {
    suppliers (id) {
        id -> Uuid,
        #[max_length = 255]
        name -> Varchar,
        #[max_length = 3]
        default_currency -> Varchar,
        created_at -> Timestamp,
        updated_at -> Timestamp,
        #[max_length = 64]
        vat_number -> Nullable<Varchar>,
        address -> Nullable<Text>,
        team_id -> Uuid,
        is_archived -> Bool,
    }
}

diesel::table! {
    tax_invoices (id) {
        id -> Uuid,
        #[max_length = 32]
        invoice_number -> Varchar,
        customer_id -> Uuid,
        issue_date -> Date,
        subtotal_ex_vat -> Numeric,
        vat_amount -> Numeric,
        total_inc_vat -> Numeric,
        amount_paid -> Numeric,
        created_at -> Timestamp,
        updated_at -> Timestamp,
        due_date -> Nullable<Date>,
        is_archive -> Bool,
        #[max_length = 32]
        payment_status -> Varchar,
        reminders_paused -> Bool,
        prices_include_vat -> Bool,
        team_id -> Uuid,
        cin7_source_payload -> Nullable<Jsonb>,
        on_account -> Bool,
        note_printed -> Nullable<Text>,
        note_internal -> Nullable<Text>,
        sales_staff_id -> Nullable<Uuid>,
        archived_at -> Nullable<Timestamptz>,
        archived_by_id -> Nullable<Uuid>,
        #[max_length = 16]
        source -> Varchar,
        vat_rate -> Numeric,
        amount_credited -> Numeric,
    }
}

diesel::table! {
    tax_rules (id) {
        id -> Uuid,
        created_at -> Timestamp,
        updated_at -> Timestamp,
        #[max_length = 255]
        name -> Varchar,
        #[max_length = 64]
        tax_code -> Varchar,
        #[max_length = 32]
        account_code -> Varchar,
        inclusive -> Bool,
        is_active -> Bool,
        percent -> Numeric,
        team_id -> Uuid,
    }
}

diesel::table! {
    team_settings (id) {
        id -> Uuid,
        team_id -> Uuid,
        vat_rate -> Numeric,
        #[max_length = 3]
        home_currency -> Varchar,
        created_at -> Timestamptz,
        updated_at -> Timestamptz,
        always_prefer_warehouse -> Bool,
        pick_priority -> Jsonb,
        legal_name -> Text,
        trading_name -> Nullable<Text>,
        address -> Text,
        vat_number -> Text,
        cipc_number -> Nullable<Text>,
        bank_name -> Nullable<Text>,
        bank_account -> Nullable<Text>,
        bank_branch_code -> Nullable<Text>,
        payment_terms_days -> Int4,
        default_receive_location_id -> Nullable<Uuid>,
        default_till_location_id -> Nullable<Uuid>,
        logo_storage_key -> Nullable<Text>,
        max_till_discount_percent -> Nullable<Numeric>,
        po_approval_threshold_zar -> Nullable<Numeric>,
        session_ttl_hours -> Int4,
        #[max_length = 255]
        smtp_host -> Nullable<Varchar>,
        smtp_port -> Nullable<Int4>,
        #[max_length = 16]
        smtp_security -> Varchar,
        #[max_length = 255]
        smtp_username -> Nullable<Varchar>,
        smtp_password_encrypted -> Nullable<Bytea>,
        #[max_length = 255]
        smtp_from_address -> Nullable<Varchar>,
        #[max_length = 255]
        smtp_from_name -> Nullable<Varchar>,
        #[max_length = 255]
        smtp_reply_to -> Nullable<Varchar>,
        #[max_length = 64]
        wa_phone_number_id -> Nullable<Varchar>,
        #[max_length = 64]
        wa_business_account_id -> Nullable<Varchar>,
        wa_access_token_encrypted -> Nullable<Bytea>,
        wa_app_secret_encrypted -> Nullable<Bytea>,
        #[max_length = 128]
        wa_invoice_template_name -> Nullable<Varchar>,
        #[max_length = 16]
        wa_template_lang -> Varchar,
        payment_reminders_enabled -> Bool,
        payment_reminder_steps -> Nullable<Jsonb>,
        payment_reminders_last_run_on -> Nullable<Date>,
        auto_process_exact_supplier_invoices -> Bool,
        label_width_mm -> Int4,
        label_height_mm -> Int4,
        label_show_name -> Bool,
        label_show_reference -> Bool,
        label_show_barcode -> Bool,
        label_show_logo -> Bool,
        till_hold_hours -> Int4,
        document_template -> Nullable<Jsonb>,
        financial_year_start_month -> Int4,
    }
}

diesel::table! {
    teams (id) {
        id -> Uuid,
        #[max_length = 255]
        name -> Varchar,
        created_at -> Timestamp,
        updated_at -> Timestamp,
        #[max_length = 63]
        slug -> Varchar,
        #[max_length = 24]
        status -> Varchar,
        #[max_length = 255]
        clerk_org_id -> Nullable<Varchar>,
        storefront_curated_catalogue -> Bool,
    }
}

diesel::table! {
    tenant_invitations (id) {
        id -> Uuid,
        created_at -> Timestamp,
        updated_at -> Timestamp,
        team_id -> Uuid,
        #[max_length = 320]
        email -> Varchar,
        #[max_length = 32]
        role -> Varchar,
        #[max_length = 255]
        clerk_invitation_id -> Nullable<Varchar>,
        #[max_length = 24]
        status -> Varchar,
        invited_by_user_id -> Uuid,
        approved_keys -> Nullable<Array<Nullable<Varchar>>>,
        reissued_from_id -> Nullable<Uuid>,
    }
}

diesel::table! {
    tenant_provisioning_attempts (id) {
        id -> Uuid,
        created_at -> Timestamp,
        updated_at -> Timestamp,
        #[max_length = 255]
        clerk_user_id -> Varchar,
        #[max_length = 63]
        slug -> Varchar,
        #[max_length = 64]
        payload_digest -> Varchar,
        #[max_length = 255]
        clerk_org_id -> Nullable<Varchar>,
        result_team_id -> Nullable<Uuid>,
    }
}

diesel::table! {
    till_baskets (id) {
        id -> Uuid,
        team_id -> Uuid,
        location_id -> Uuid,
        user_id -> Uuid,
        customer_id -> Nullable<Uuid>,
        #[max_length = 500]
        note -> Nullable<Varchar>,
        pick_id -> Nullable<Uuid>,
        linked_pick_ids -> Jsonb,
        lines -> Jsonb,
        version -> Int4,
        last_operation_id -> Nullable<Uuid>,
        created_at -> Timestamptz,
        updated_at -> Timestamptz,
        expires_at -> Nullable<Timestamptz>,
        expired_at -> Nullable<Timestamptz>,
        note_printed -> Nullable<Text>,
        note_internal -> Nullable<Text>,
        sales_staff_id -> Nullable<Uuid>,
        quote_id -> Nullable<Uuid>,
    }
}

diesel::table! {
    transfer_lines (id) {
        id -> Uuid,
        transfer_id -> Uuid,
        sku_id -> Uuid,
        qty_dispatched -> Numeric,
        qty_received -> Nullable<Numeric>,
        from_bin_id -> Nullable<Uuid>,
        to_bin_id -> Nullable<Uuid>,
        unit_cost_zar -> Nullable<Numeric>,
        created_at -> Timestamp,
        updated_at -> Timestamp,
        team_id -> Uuid,
    }
}

diesel::table! {
    transfers (id) {
        id -> Uuid,
        transfer_number -> Text,
        #[max_length = 32]
        status -> Varchar,
        from_location_id -> Uuid,
        to_location_id -> Uuid,
        created_by_user_id -> Uuid,
        dispatched_at -> Nullable<Timestamp>,
        dispatched_by_user_id -> Nullable<Uuid>,
        received_at -> Nullable<Timestamp>,
        received_by_user_id -> Nullable<Uuid>,
        received_display_name -> Nullable<Text>,
        notes -> Nullable<Text>,
        created_at -> Timestamp,
        updated_at -> Timestamp,
        pick_id -> Nullable<Uuid>,
        team_id -> Uuid,
    }
}

diesel::table! {
    unit_cost_audit (id) {
        id -> Uuid,
        sku_id -> Uuid,
        location_id -> Nullable<Uuid>,
        po_id -> Nullable<Uuid>,
        po_line_id -> Nullable<Uuid>,
        old_cost_zar -> Nullable<Numeric>,
        new_cost_zar -> Numeric,
        changed_by_user_id -> Uuid,
        #[max_length = 32]
        source -> Varchar,
        note -> Nullable<Text>,
        created_at -> Timestamptz,
        updated_at -> Timestamptz,
        team_id -> Uuid,
    }
}

diesel::table! {
    users (id) {
        id -> Uuid,
        team_id -> Uuid,
        email -> Citext,
        password_hash -> Varchar,
        #[max_length = 255]
        display_name -> Nullable<Varchar>,
        #[max_length = 32]
        role -> Varchar,
        is_disabled -> Bool,
        created_at -> Timestamp,
        updated_at -> Timestamp,
        default_location_id -> Nullable<Uuid>,
        token_version -> Int4,
        #[max_length = 255]
        clerk_user_id -> Nullable<Varchar>,
        #[max_length = 255]
        staff_tab_session_id -> Nullable<Varchar>,
        #[max_length = 64]
        staff_tab_digest -> Nullable<Varchar>,
    }
}

diesel::table! {
    vat201_period_events (id) {
        id -> Uuid,
        period_id -> Uuid,
        #[max_length = 32]
        action -> Varchar,
        snapshot_json -> Nullable<Jsonb>,
        actor_user_id -> Uuid,
        #[max_length = 512]
        reason -> Nullable<Varchar>,
        created_at -> Timestamp,
        team_id -> Uuid,
    }
}

diesel::table! {
    vat201_periods (id) {
        id -> Uuid,
        period_from -> Date,
        period_to -> Date,
        #[max_length = 32]
        status -> Varchar,
        snapshot_json -> Nullable<Jsonb>,
        locked_at -> Nullable<Timestamp>,
        locked_by_user_id -> Nullable<Uuid>,
        #[max_length = 512]
        reopen_reason -> Nullable<Varchar>,
        created_at -> Timestamp,
        updated_at -> Timestamp,
        team_id -> Uuid,
    }
}

diesel::joinable!(accounts -> teams (team_id));
diesel::joinable!(archive_credit_note_lines -> teams (team_id));
diesel::joinable!(archive_credit_notes -> teams (team_id));
diesel::joinable!(bank_import_line_allocations -> teams (team_id));
diesel::joinable!(bank_import_lines -> teams (team_id));
diesel::joinable!(bank_imports -> teams (team_id));
diesel::joinable!(bank_rules -> teams (team_id));
diesel::joinable!(bill_attachments -> teams (team_id));
diesel::joinable!(bill_attachments -> users (uploaded_by_id));
diesel::joinable!(bill_lines -> teams (team_id));
diesel::joinable!(bills -> teams (team_id));
diesel::joinable!(bin_stock -> teams (team_id));
diesel::joinable!(books_events -> teams (team_id));
diesel::joinable!(books_events -> users (actor_user_id));
diesel::joinable!(books_period_events -> teams (team_id));
diesel::joinable!(books_period_events -> users (actor_user_id));
diesel::joinable!(books_periods -> teams (team_id));
diesel::joinable!(books_periods -> users (locked_by_user_id));
diesel::joinable!(category_account_maps -> teams (team_id));
diesel::joinable!(cin7_import_runs -> teams (team_id));
diesel::joinable!(cin7_import_runs -> users (user_id));
diesel::joinable!(comms_messages -> teams (team_id));
diesel::joinable!(comms_messages -> users (actor_user_id));
diesel::joinable!(credit_notes -> teams (team_id));
diesel::joinable!(customer_addresses -> teams (team_id));
diesel::joinable!(customer_contacts -> teams (team_id));
diesel::joinable!(customer_portal_users -> teams (team_id));
diesel::joinable!(customers -> teams (team_id));
diesel::joinable!(deliveries -> teams (team_id));
diesel::joinable!(deliveries -> users (created_by_user_id));
diesel::joinable!(delivery_lines -> teams (team_id));
diesel::joinable!(document_sequences -> teams (team_id));
diesel::joinable!(held_sale_operations -> teams (team_id));
diesel::joinable!(held_sales -> teams (team_id));
diesel::joinable!(home_layouts -> teams (team_id));
diesel::joinable!(home_layouts -> users (user_id));
diesel::joinable!(invoice_lines -> teams (team_id));
diesel::joinable!(journal_entries -> teams (team_id));
diesel::joinable!(journal_lines -> teams (team_id));
diesel::joinable!(landing_bills -> teams (team_id));
diesel::joinable!(layby_lines -> teams (team_id));
diesel::joinable!(layby_payments -> teams (team_id));
diesel::joinable!(laybys -> teams (team_id));
diesel::joinable!(laybys -> users (created_by_user_id));
diesel::joinable!(location_bins -> teams (team_id));
diesel::joinable!(location_stock -> teams (team_id));
diesel::joinable!(locations -> teams (team_id));
diesel::joinable!(materials -> teams (team_id));
diesel::joinable!(mcp_action_activity -> teams (team_id));
diesel::joinable!(mcp_operations -> teams (team_id));
diesel::joinable!(mcp_token_activity -> teams (team_id));
diesel::joinable!(mcp_tokens -> teams (team_id));
diesel::joinable!(memberships -> teams (team_id));
diesel::joinable!(memberships -> users (user_id));
diesel::joinable!(ops_commerce_acknowledgements -> teams (team_id));
diesel::joinable!(ops_commerce_refunds -> users (requested_by_user_id));
diesel::joinable!(password_reset_tokens -> users (user_id));
diesel::joinable!(payment_allocations -> teams (team_id));
diesel::joinable!(payment_reminder_sends -> teams (team_id));
diesel::joinable!(payment_reminder_sends -> users (actor_user_id));
diesel::joinable!(payment_terms -> teams (team_id));
diesel::joinable!(payments -> teams (team_id));
diesel::joinable!(payments -> users (voided_by_id));
diesel::joinable!(pick_allocations -> teams (team_id));
diesel::joinable!(pick_lines -> teams (team_id));
diesel::joinable!(picks -> teams (team_id));
diesel::joinable!(po_lines -> teams (team_id));
diesel::joinable!(portal_access -> teams (organisation_id));
diesel::joinable!(portal_invitations -> teams (organisation_id));
diesel::joinable!(portal_invitations -> users (invited_by_user_id));
diesel::joinable!(price_list_items -> teams (team_id));
diesel::joinable!(price_lists -> teams (team_id));
diesel::joinable!(product_group_variants -> teams (team_id));
diesel::joinable!(product_groups -> teams (team_id));
diesel::joinable!(proformas -> teams (team_id));
diesel::joinable!(purchase_orders -> teams (team_id));
diesel::joinable!(quote_lines -> teams (team_id));
diesel::joinable!(quotes -> teams (team_id));
diesel::joinable!(quotes -> users (created_by_user_id));
diesel::joinable!(record_workspace_batches -> teams (team_id));
diesel::joinable!(record_workspace_batches -> users (actor_user_id));
diesel::joinable!(repeating_invoice_lines -> teams (team_id));
diesel::joinable!(repeating_invoices -> teams (team_id));
diesel::joinable!(repeating_invoices -> users (created_by));
diesel::joinable!(role_permissions -> teams (team_id));
diesel::joinable!(roles -> teams (team_id));
diesel::joinable!(sales_order_lines -> teams (team_id));
diesel::joinable!(sales_order_payments -> teams (team_id));
diesel::joinable!(sales_orders -> teams (team_id));
diesel::joinable!(sales_orders -> users (created_by_user_id));
diesel::joinable!(sales_staff -> teams (team_id));
diesel::joinable!(sku_bom_lines -> teams (team_id));
diesel::joinable!(sku_categories -> teams (team_id));
diesel::joinable!(sku_materials -> teams (team_id));
diesel::joinable!(sku_stock -> teams (team_id));
diesel::joinable!(sku_supplier_prices -> teams (team_id));
diesel::joinable!(skus -> teams (team_id));
diesel::joinable!(skus -> users (archived_by_id));
diesel::joinable!(stock_adjustment_lines -> teams (team_id));
diesel::joinable!(stock_adjustments -> teams (team_id));
diesel::joinable!(stock_adjustments -> users (created_by_user_id));
diesel::joinable!(stock_reservation_changes -> teams (team_id));
diesel::joinable!(stock_reservations -> skus (sku_id));
diesel::joinable!(stock_reservations -> teams (team_id));
diesel::joinable!(stock_return_lines -> teams (team_id));
diesel::joinable!(stock_returns -> teams (team_id));
diesel::joinable!(stock_returns -> users (created_by_user_id));
diesel::joinable!(stocktake_lines -> teams (team_id));
diesel::joinable!(stocktakes -> teams (team_id));
diesel::joinable!(stocktakes -> users (created_by_user_id));
diesel::joinable!(storefront_catalogue_events -> teams (team_id));
diesel::joinable!(storefront_stock_request_reports -> teams (team_id));
diesel::joinable!(supplier_addresses -> teams (team_id));
diesel::joinable!(supplier_contacts -> teams (team_id));
diesel::joinable!(suppliers -> teams (team_id));
diesel::joinable!(tax_invoices -> teams (team_id));
diesel::joinable!(tax_invoices -> users (archived_by_id));
diesel::joinable!(tax_rules -> teams (team_id));
diesel::joinable!(team_settings -> teams (team_id));
diesel::joinable!(tenant_invitations -> teams (team_id));
diesel::joinable!(tenant_invitations -> users (invited_by_user_id));
diesel::joinable!(tenant_provisioning_attempts -> teams (result_team_id));
diesel::joinable!(till_baskets -> teams (team_id));
diesel::joinable!(till_baskets -> users (user_id));
diesel::joinable!(transfer_lines -> teams (team_id));
diesel::joinable!(transfers -> teams (team_id));
diesel::joinable!(unit_cost_audit -> teams (team_id));
diesel::joinable!(unit_cost_audit -> users (changed_by_user_id));
diesel::joinable!(users -> teams (team_id));
diesel::joinable!(vat201_period_events -> teams (team_id));
diesel::joinable!(vat201_period_events -> users (actor_user_id));
diesel::joinable!(vat201_periods -> teams (team_id));
diesel::joinable!(vat201_periods -> users (locked_by_user_id));

diesel::allow_tables_to_appear_in_same_query!(
    accounts,
    archive_credit_note_lines,
    archive_credit_notes,
    bank_import_line_allocations,
    bank_import_lines,
    bank_imports,
    bank_rules,
    bill_attachments,
    bill_lines,
    bills,
    bin_stock,
    books_events,
    books_period_events,
    books_periods,
    category_account_maps,
    cin7_import_runs,
    clerk_webhook_events,
    comms_messages,
    credit_notes,
    customer_addresses,
    customer_contacts,
    customer_portal_users,
    customers,
    deliveries,
    delivery_lines,
    document_sequences,
    held_sale_operations,
    held_sales,
    home_layouts,
    invoice_lines,
    journal_entries,
    journal_lines,
    landing_bills,
    layby_lines,
    layby_payments,
    laybys,
    location_bins,
    location_stock,
    locations,
    materials,
    mcp_action_activity,
    mcp_operations,
    mcp_token_activity,
    mcp_tokens,
    memberships,
    ops_commerce_acknowledgements,
    ops_commerce_fulfillment_events,
    ops_commerce_orders,
    ops_commerce_refund_events,
    ops_commerce_refunds,
    password_reset_tokens,
    payment_allocations,
    payment_reminder_sends,
    payment_terms,
    payments,
    pick_allocations,
    pick_lines,
    picks,
    po_lines,
    portal_access,
    portal_invitations,
    price_list_items,
    price_lists,
    product_group_variants,
    product_groups,
    proformas,
    purchase_orders,
    quote_lines,
    quotes,
    record_workspace_batches,
    release_migration_receipts,
    repeating_invoice_lines,
    repeating_invoices,
    role_permissions,
    roles,
    sales_order_lines,
    sales_order_payments,
    sales_orders,
    sales_staff,
    sku_bom_lines,
    sku_categories,
    sku_materials,
    sku_stock,
    sku_supplier_prices,
    skus,
    stock_adjustment_lines,
    stock_adjustments,
    stock_reservation_changes,
    stock_reservations,
    stock_return_lines,
    stock_returns,
    stocktake_lines,
    stocktakes,
    storefront_catalogue_events,
    storefront_stock_request_reports,
    supplier_addresses,
    supplier_contacts,
    suppliers,
    tax_invoices,
    tax_rules,
    team_settings,
    teams,
    tenant_invitations,
    tenant_provisioning_attempts,
    till_baskets,
    transfer_lines,
    transfers,
    unit_cost_audit,
    users,
    vat201_period_events,
    vat201_periods,
);
