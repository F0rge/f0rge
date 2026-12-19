-- Shared synthetic fixture for SkuArchiveService.impact and the Rust archive impact test.
BEGIN;
SET LOCAL app.tenant_id = '00000000-0000-0000-0000-000000000101';
SET LOCAL firstout.kit_snapshot_writer = '1';
INSERT INTO teams (id, name, slug, created_at, updated_at)
VALUES ('00000000-0000-0000-0000-000000000101', 'Archive fingerprint', 'archive-fingerprint', now(), now());
INSERT INTO users (id, team_id, email, password_hash, role, created_at, updated_at)
VALUES ('00000000-0000-0000-0000-000000000102', '00000000-0000-0000-0000-000000000101',
        'archive-fingerprint@example.com', 'synthetic', 'owner', now(), now());
INSERT INTO customers (id, name, created_at, updated_at)
VALUES ('00000000-0000-0000-0000-000000000103', 'Archive customer', now(), now());
INSERT INTO suppliers (id, name, created_at, updated_at)
VALUES ('00000000-0000-0000-0000-000000000104', 'Archive supplier', now(), now());
INSERT INTO locations (id, name, type, created_at, updated_at) VALUES
    ('00000000-0000-0000-0000-000000000105', 'Zürich 🪑', 'warehouse', now(), now()),
    ('00000000-0000-0000-0000-000000000106', 'Cape warehouse', 'warehouse', now(), now());
INSERT INTO location_bins (id, location_id, code, row_code, bay, level, created_at, updated_at)
VALUES ('00000000-0000-0000-0000-000000000107', '00000000-0000-0000-0000-000000000105',
        'A-1-1', 'A', 1, 1, now(), now());
INSERT INTO skus (id, our_ref, our_barcode, name, design, fabric, created_at, updated_at) VALUES
    ('00000000-0000-0000-0000-000000000110', 'FP-KIT', 'FP-KIT', 'Kit', 'Kit', '-', now(), '2030-01-02 04:05:06.0101'),
    ('00000000-0000-0000-0000-000000000111', 'FP-PART', 'FP-PART', 'Part', 'Part', '-', now(), '2030-01-02 04:05:06');
INSERT INTO sku_bom_lines (id, parent_sku_id, component_sku_id, qty, created_at, updated_at)
VALUES ('00000000-0000-0000-0000-000000000112', '00000000-0000-0000-0000-000000000110',
        '00000000-0000-0000-0000-000000000111', 2.2500, now(), now());
INSERT INTO location_stock (id, sku_id, location_id, on_hand, created_at, updated_at) VALUES
    ('00000000-0000-0000-0000-000000000113', '00000000-0000-0000-0000-000000000110',
     '00000000-0000-0000-0000-000000000105', 2.5000, now(), now()),
    ('00000000-0000-0000-0000-000000000114', '00000000-0000-0000-0000-000000000110',
     '00000000-0000-0000-0000-000000000106', 0, now(), now());
INSERT INTO bin_stock (id, sku_id, bin_id, on_hand, created_at, updated_at)
VALUES ('00000000-0000-0000-0000-000000000115', '00000000-0000-0000-0000-000000000110',
        '00000000-0000-0000-0000-000000000107', 2.5000, now(), now());
INSERT INTO sku_stock (id, sku_id, on_order, created_at, updated_at)
VALUES ('00000000-0000-0000-0000-000000000116', '00000000-0000-0000-0000-000000000110', 4.5000, now(), now());

INSERT INTO quotes (id, quote_number, customer_id, status, subtotal_ex_vat, vat_amount, total_inc_vat, created_by_user_id, created_at, updated_at)
VALUES ('00000000-0000-0000-0000-000000000120', 'FP-Q', '00000000-0000-0000-0000-000000000103', 'sent',
        4.40, 0.66, 5.06, '00000000-0000-0000-0000-000000000102', now(), '2030-02-01 04:05:06.01');
INSERT INTO quote_lines (id, quote_id, sku_id, qty, unit_ex_vat, discount_percent, description, notes, created_at, updated_at) VALUES
    ('00000000-0000-0000-0000-000000000122', '00000000-0000-0000-0000-000000000120', '00000000-0000-0000-0000-000000000110',
     1, 2.20, 0, 'First physically', NULL, '2030-02-01 01:02:03', '2030-02-01 06:07:08'),
    ('00000000-0000-0000-0000-000000000121', '00000000-0000-0000-0000-000000000120', '00000000-0000-0000-0000-000000000110',
     1, 2.20, 1.50, 'Café 🪑', E'Quote\nline', '2030-02-01 01:02:03.123456', '2030-02-01 06:07:08.001');
INSERT INTO sales_orders (id, so_number, customer_id, status, hold_stock, awaiting_stock, subtotal_ex_vat, vat_amount, total_inc_vat, amount_paid, created_at, updated_at)
VALUES ('00000000-0000-0000-0000-000000000130', 'FP-SO', '00000000-0000-0000-0000-000000000103', 'open', false, false,
        1, 0.15, 1.15, 0, now(), '2030-03-01 04:05:06.02');
INSERT INTO sales_order_lines (id, sales_order_id, sku_id, qty, unit_ex_vat, description, held_qty, fulfillment_promise, kit_hold, created_at, updated_at)
VALUES ('00000000-0000-0000-0000-000000000131', '00000000-0000-0000-0000-000000000130', '00000000-0000-0000-0000-000000000110',
        1, 1.00, 'Sales order', 0, $doc${"z":false,"a":[null,"Crème 'd'",2.0,1e-5,{"\"": "\u00a0\n"}]}$doc$,
        '{"items": [], "valid": true}', '2030-03-01 01:02:03', '2030-03-01 06:07:08.004');
INSERT INTO laybys (id, layby_number, customer_id, location_id, due_date, hold_stock, status, subtotal_ex_vat, vat_amount, total_inc_vat,
                    amount_paid, created_by_user_id, created_at, updated_at)
VALUES ('00000000-0000-0000-0000-000000000140', 'FP-L', '00000000-0000-0000-0000-000000000103', '00000000-0000-0000-0000-000000000105',
        '2030-04-04', false, 'ready', 1, 0.15, 1.15, 0, '00000000-0000-0000-0000-000000000102', now(), '2030-04-01 04:05:06.03');
INSERT INTO layby_lines (id, layby_id, sku_id, qty, unit_ex_vat, hold_unit_cost_zar, kit_hold, created_at, updated_at)
VALUES ('00000000-0000-0000-0000-000000000141', '00000000-0000-0000-0000-000000000140', '00000000-0000-0000-0000-000000000110',
        1, 1.00, 0.1234, '["é", false]', '2030-04-01 01:02:03', '2030-04-01 06:07:08.005');
INSERT INTO purchase_orders (id, po_number, supplier_id, status, created_at, updated_at)
VALUES ('00000000-0000-0000-0000-000000000150', 'FP-PO', '00000000-0000-0000-0000-000000000104', 'landed', now(), '2030-05-01 04:05:06');
INSERT INTO po_lines (id, po_id, sku_id, supplier_code, qty, factory_unit_amount, unit_cost_zar, created_at, updated_at)
VALUES ('00000000-0000-0000-0000-000000000151', '00000000-0000-0000-0000-000000000150', '00000000-0000-0000-0000-000000000110',
        'Línea', 4.5000, 0.0001, 12.3400, '2030-05-01 01:02:03', '2030-05-01 06:07:08');
INSERT INTO transfers (id, transfer_number, status, from_location_id, to_location_id, created_by_user_id, created_at, updated_at)
VALUES ('00000000-0000-0000-0000-000000000160', 'FP-X', 'in_transit', '00000000-0000-0000-0000-000000000105',
        '00000000-0000-0000-0000-000000000106', '00000000-0000-0000-0000-000000000102', now(), '2030-06-01 04:05:06');
INSERT INTO transfer_lines (id, transfer_id, sku_id, qty_dispatched, from_bin_id, created_at, updated_at)
VALUES ('00000000-0000-0000-0000-000000000161', '00000000-0000-0000-0000-000000000160', '00000000-0000-0000-0000-000000000110',
        1.2500, '00000000-0000-0000-0000-000000000107', '2030-06-01 01:02:03', '2030-06-01 06:07:08');
INSERT INTO deliveries (id, delivery_number, source_type, layby_id, location_id, status, created_by_user_id, created_at, updated_at)
VALUES ('00000000-0000-0000-0000-000000000170', 'FP-D', 'layby', '00000000-0000-0000-0000-000000000140',
        '00000000-0000-0000-0000-000000000105', 'packed', '00000000-0000-0000-0000-000000000102', now(), '2030-07-01 04:05:06');
INSERT INTO delivery_lines (id, delivery_id, sku_id, description, qty, sort_order, created_at, updated_at)
VALUES ('00000000-0000-0000-0000-000000000171', '00000000-0000-0000-0000-000000000170', '00000000-0000-0000-0000-000000000110',
        'Delivery', 1, 3, '2030-07-01 01:02:03', '2030-07-01 06:07:08');
INSERT INTO stocktakes (id, location_id, status, started_at, created_by_user_id, created_at, updated_at)
VALUES ('00000000-0000-0000-0000-000000000180', '00000000-0000-0000-0000-000000000105', 'in_progress',
        '2030-08-01', '00000000-0000-0000-0000-000000000102', now(), '2030-08-01 04:05:06');
INSERT INTO stocktake_lines (id, stocktake_id, sku_id, expected_qty, counted_qty, created_at, updated_at)
VALUES ('00000000-0000-0000-0000-000000000181', '00000000-0000-0000-0000-000000000180', '00000000-0000-0000-0000-000000000110',
        2.5000, 0, '2030-08-01 01:02:03', '2030-08-01 06:07:08');
INSERT INTO stock_adjustments (id, location_id, reason, status, created_by_user_id, created_at, updated_at)
VALUES ('00000000-0000-0000-0000-000000000190', '00000000-0000-0000-0000-000000000105', 'damage', 'draft',
        '00000000-0000-0000-0000-000000000102', now(), '2030-09-01 04:05:06');
INSERT INTO stock_adjustment_lines (id, adjustment_id, sku_id, qty_delta, unit_cost_zar, created_at, updated_at)
VALUES ('00000000-0000-0000-0000-000000000191', '00000000-0000-0000-0000-000000000190', '00000000-0000-0000-0000-000000000110',
        -0.2500, 1.1000, '2030-09-01 01:02:03', '2030-09-01 06:07:08');
INSERT INTO tax_invoices (id, invoice_number, customer_id, issue_date, subtotal_ex_vat, vat_amount, total_inc_vat, created_at, updated_at)
VALUES ('00000000-0000-0000-0000-000000000201', 'FP-I', '00000000-0000-0000-0000-000000000103', '2030-10-01', 1, 0.15, 1.15, now(), now());
INSERT INTO invoice_lines (id, invoice_id, description, qty, unit_ex_vat, ex_vat, inc_vat, vat_amount, sku_id)
VALUES ('00000000-0000-0000-0000-000000000202', '00000000-0000-0000-0000-000000000201', 'Returned', 1, 1, 1, 1.15, 0.15,
        '00000000-0000-0000-0000-000000000110');
INSERT INTO stock_returns (id, return_number, invoice_id, location_id, reason, disposition, status, created_by_user_id, created_at, updated_at)
VALUES ('00000000-0000-0000-0000-000000000210', 'FP-R', '00000000-0000-0000-0000-000000000201', '00000000-0000-0000-0000-000000000105',
        'unwanted', 'restock', 'draft', '00000000-0000-0000-0000-000000000102', now(), '2030-10-01 04:05:06');
INSERT INTO stock_return_lines (id, return_id, invoice_line_id, sku_id, qty, created_at, updated_at)
VALUES ('00000000-0000-0000-0000-000000000211', '00000000-0000-0000-0000-000000000210', '00000000-0000-0000-0000-000000000202',
        '00000000-0000-0000-0000-000000000110', 1, '2030-10-01 01:02:03', '2030-10-01 06:07:08');
INSERT INTO picks (id, number, source_type, kit_sku_id, kit_qty, status, created_at, updated_at)
VALUES ('00000000-0000-0000-0000-000000000220', 'FP-P', 'till', '00000000-0000-0000-0000-000000000110', 1, 'staged', now(), '2030-11-01 04:05:06');
INSERT INTO pick_lines (id, pick_id, sku_id, qty_needed, created_at, updated_at)
VALUES ('00000000-0000-0000-0000-000000000221', '00000000-0000-0000-0000-000000000220', '00000000-0000-0000-0000-000000000111',
        2, '2030-11-01 01:02:03', '2030-11-01 06:07:08');
COMMIT;
