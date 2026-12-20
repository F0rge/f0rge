//! Return quantities and reversal of the amounts booked by the original sale.

use std::collections::{HashMap, HashSet};

use rust_decimal::Decimal;
use serde::Serialize;
use utoipa::ToSchema;
use uuid::Uuid;

use super::{
    credit_notes::CreditedAmounts,
    error::{Error, Result},
    money::cents,
    tax_invoices::{InvoiceLine, KitFulfillment},
    time::Timestamp,
};
use crate::text_enum;

text_enum! {
    pub enum StockReturnReason {
        Damaged = "damaged", Unwanted = "unwanted", WrongItem = "wrong_item", Other = "other"
    }
}

text_enum! {
    pub enum StockReturnDisposition { Restock = "restock", WriteOff = "write_off" }
}

text_enum! {
    pub enum StockReturnStatus { Draft = "draft", Completed = "completed", Cancelled = "cancelled" }
}

#[derive(Debug)]
pub struct NewStockReturn {
    pub invoice_id: Uuid,
    pub location_id: Uuid,
    pub reason: StockReturnReason,
    pub disposition: StockReturnDisposition,
    pub notes: Option<String>,
    pub lines: Vec<RequestedReturnLine>,
}

#[derive(Debug, Clone, Copy)]
pub struct RequestedReturnLine {
    pub invoice_line_id: Uuid,
    pub sku_id: Option<Uuid>,
    pub qty: i32,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct StockReturnLineResponse {
    pub id: Uuid,
    pub invoice_line_id: Uuid,
    pub sku_id: Option<Uuid>,
    pub description: String,
    pub qty: i32,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub unit_ex_vat: Decimal,
}

impl From<&StockReturnLineResponse> for RequestedReturnLine {
    fn from(line: &StockReturnLineResponse) -> Self {
        Self {
            invoice_line_id: line.invoice_line_id,
            sku_id: line.sku_id,
            qty: line.qty,
        }
    }
}

macro_rules! return_response {
    ($model:ident $(, $field:ident: $type:ty)?) => {
        #[derive(Debug, Serialize, ToSchema)]
        pub struct $model {
            pub id: Uuid,
            pub return_number: String,
            pub invoice_id: Uuid,
            pub invoice_number: String,
            pub location_id: Uuid,
            pub location_name: String,
            pub credit_note_id: Option<Uuid>,
            pub reason: StockReturnReason,
            pub disposition: StockReturnDisposition,
            pub status: StockReturnStatus,
            pub notes: Option<String>,
            pub created_at: Timestamp,
            pub updated_at: Timestamp,
            $(pub $field: $type,)?
        }
    };
}

return_response!(StockReturnListItem);
return_response!(StockReturnResponse, lines: Vec<StockReturnLineResponse>);

impl StockReturnListItem {
    pub fn with_lines(self, lines: Vec<StockReturnLineResponse>) -> StockReturnResponse {
        StockReturnResponse {
            id: self.id,
            return_number: self.return_number,
            invoice_id: self.invoice_id,
            invoice_number: self.invoice_number,
            location_id: self.location_id,
            location_name: self.location_name,
            credit_note_id: self.credit_note_id,
            reason: self.reason,
            disposition: self.disposition,
            status: self.status,
            notes: self.notes,
            created_at: self.created_at,
            updated_at: self.updated_at,
            lines,
        }
    }
}

pub fn validate_lines(
    lines: &[RequestedReturnLine],
    sold: &HashMap<Uuid, InvoiceLine>,
) -> Result<()> {
    let mut seen = HashSet::new();
    for line in lines {
        if !seen.insert(line.invoice_line_id) {
            return Err(Error::validation("Duplicate invoice line on return"));
        }
        let invoice_line = sold
            .get(&line.invoice_line_id)
            .ok_or_else(|| Error::validation("Invoice line does not belong to this invoice"))?;
        if line.qty > invoice_line.qty {
            return Err(Error::validation(
                "Return quantity exceeds invoice line quantity",
            ));
        }
    }
    Ok(())
}

pub fn credit_amounts(
    lines: &[RequestedReturnLine],
    sold: &HashMap<Uuid, InvoiceLine>,
) -> CreditedAmounts {
    let mut result = CreditedAmounts {
        subtotal_ex_vat: Decimal::ZERO,
        vat_amount: Decimal::ZERO,
        total_inc_vat: Decimal::ZERO,
        sales_splits: Vec::new(),
    };
    for line in lines {
        let invoice = &sold[&line.invoice_line_id];
        let (ex, vat, inc) = if line.qty == invoice.qty {
            (invoice.ex_vat, invoice.vat_amount, invoice.inc_vat)
        } else {
            // Use the posted extended line. Its displayed unit price can round differently.
            let ex = cents(invoice.ex_vat * Decimal::from(line.qty) / Decimal::from(invoice.qty));
            let vat =
                cents(invoice.vat_amount * Decimal::from(line.qty) / Decimal::from(invoice.qty));
            (ex, vat, ex + vat)
        };
        result.subtotal_ex_vat += ex;
        result.vat_amount += vat;
        result.total_inc_vat += inc;
        result.sales_splits.push((invoice.sku_id, ex));
    }
    result
}

#[derive(Debug)]
pub struct RestockMovement {
    pub sku_id: Uuid,
    pub qty: Decimal,
    pub unit_cost_zar: Decimal,
    pub cogs_code: String,
    pub cogs_zar: Decimal,
}

pub fn kit_restock(kit: &KitFulfillment, sold: i32, returned: i32) -> Result<Vec<RestockMovement>> {
    let mut remaining = HashMap::<_, i64>::new();
    for component in &kit.components {
        *remaining.entry(component.sku_id).or_default() += i64::from(component.qty);
    }
    for quantity in remaining.values_mut() {
        let scaled = *quantity * i64::from(returned);
        if scaled % i64::from(sold) != 0 {
            return Err(Error::validation(
                "This kit quantity would return part of a component. Change the return quantity or select Write off.",
            ));
        }
        *quantity = scaled / i64::from(sold);
    }
    let mut movements = Vec::new();
    for component in &kit.components {
        let remaining = remaining.entry(component.sku_id).or_default();
        let qty = (*remaining).min(i64::from(component.qty));
        if qty == 0 {
            continue;
        }
        *remaining -= qty;
        let qty = Decimal::from(qty);
        movements.push(RestockMovement {
            sku_id: component.sku_id,
            qty,
            unit_cost_zar: component.unit_cost_zar,
            cogs_code: kit.cogs_account_code.clone(),
            cogs_zar: cents(component.total_zar * qty / Decimal::from(component.qty)),
        });
    }
    Ok(movements)
}
