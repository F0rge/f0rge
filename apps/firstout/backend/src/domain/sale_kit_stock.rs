//! Plans to sell the exact components picked or held for a kit.

use std::collections::BTreeMap;

use rust_decimal::Decimal;
use uuid::Uuid;

use super::error::{Error, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocumentPickSource {
    Layby,
    SalesOrder,
}

impl DocumentPickSource {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Layby => "layby",
            Self::SalesOrder => "sales_order",
        }
    }
}

#[derive(Debug, Clone)]
pub struct KitPick {
    pub id: Uuid,
    pub number: String,
    pub kit_sku_id: Option<Uuid>,
    pub kit_qty: Option<i32>,
    pub status: String,
    pub staging_location_id: Option<Uuid>,
    pub invoice_id: Option<Uuid>,
    pub sales_order_line_id: Option<Uuid>,
    pub lines: Vec<PickLine>,
}

#[derive(Debug, Clone)]
pub struct PickLine {
    pub sku_id: Uuid,
    pub sku_ref: String,
    pub qty_needed: i32,
    pub allocations: Vec<(Uuid, i32)>,
}

#[derive(Debug, Clone)]
pub struct StagingTransfer {
    pub id: Uuid,
    pub from_location_id: Uuid,
    pub to_location_id: Uuid,
    pub status: String,
    pub lines: Vec<StagingTransferLine>,
}

#[derive(Debug, Clone)]
pub struct StagingTransferLine {
    pub sku_id: Uuid,
    pub qty_dispatched: Decimal,
    pub qty_received: Option<Decimal>,
}

type OriginSku = (Uuid, Uuid);

pub struct StagingCoverage {
    pub missing: BTreeMap<OriginSku, Decimal>,
    pub pending: BTreeMap<OriginSku, Decimal>,
}

impl StagingCoverage {
    pub fn ready(&self) -> bool {
        self.missing.is_empty() && self.pending.is_empty()
    }
}

/// A draft or dispatch prevents a duplicate staging attempt. A receipt satisfies the allocation.
pub fn staging_coverage(
    pick: &KitPick,
    destination: Uuid,
    transfers: &[StagingTransfer],
) -> Option<StagingCoverage> {
    if pick.lines.is_empty() {
        return None;
    }
    let mut required = BTreeMap::<_, Decimal>::new();
    for line in &pick.lines {
        if line
            .allocations
            .iter()
            .map(|(_, qty)| i64::from(*qty))
            .sum::<i64>()
            != i64::from(line.qty_needed)
        {
            return None;
        }
        for &(origin, qty) in &line.allocations {
            if origin != destination {
                *required.entry((origin, line.sku_id)).or_default() += Decimal::from(qty);
            }
        }
    }
    let mut pending = BTreeMap::<_, Decimal>::new();
    for transfer in transfers
        .iter()
        .filter(|transfer| transfer.status != "cancelled")
    {
        if transfer.to_location_id != destination || transfer.lines.is_empty() {
            return None;
        }
        for line in &transfer.lines {
            let key = (transfer.from_location_id, line.sku_id);
            let received = transfer.status == "received";
            let qty = if received {
                line.qty_received?
            } else {
                line.qty_dispatched
            };
            let remaining = required.get_mut(&key)?;
            if qty <= Decimal::ZERO || qty > *remaining {
                return None;
            }
            *remaining -= qty;
            if !received {
                *pending.entry(key).or_default() += qty;
            }
        }
    }
    required.retain(|_, qty| !qty.is_zero());
    Some(StagingCoverage {
        missing: required,
        pending,
    })
}

#[derive(Debug, Clone)]
pub struct StockWithdrawal {
    pub sku_id: Uuid,
    pub location_id: Uuid,
    pub qty: i32,
    pub sku_ref: String,
}

pub struct DocumentKitPick {
    pub pick_id: Uuid,
    pub pick_number: String,
    pub location_id: Uuid,
    pub withdrawals: Vec<StockWithdrawal>,
    pub kit_qty: i32,
}

impl DocumentKitPick {
    pub fn requirements_for(&self, qty: i32) -> Result<Vec<(Uuid, i32)>> {
        self.withdrawals
            .iter()
            .map(|item| {
                let needed = i64::from(item.qty) * i64::from(qty);
                let total = i64::from(self.kit_qty);
                if total == 0 || needed % total != 0 {
                    return Err(Error::conflict(format!(
                        "Pick {} cannot be divided into whole components",
                        self.pick_number
                    )));
                }
                let needed = i32::try_from(needed / total).map_err(Error::internal)?;
                Ok((item.sku_id, needed))
            })
            .collect()
    }
}

pub fn withdrawals(pick: &KitPick, transfers: &[StagingTransfer]) -> Result<Vec<StockWithdrawal>> {
    let transfers_required = || {
        Error::conflict(format!(
            "Receive the staging transfers for pick {} before selling it",
            pick.number
        ))
    };
    let staging = if pick.status == "staged" {
        let location = pick.staging_location_id.ok_or_else(|| {
            Error::conflict(format!("Pick {} has no staging location", pick.number))
        })?;
        if !staging_coverage(pick, location, transfers).is_some_and(|coverage| coverage.ready()) {
            return Err(transfers_required());
        }
        Some(location)
    } else {
        if pick.status == "picking"
            || transfers
                .iter()
                .any(|transfer| transfer.status != "cancelled")
        {
            return Err(transfers_required());
        }
        None
    };
    let mut withdrawals = Vec::new();
    for line in &pick.lines {
        if line
            .allocations
            .iter()
            .map(|(_, qty)| i64::from(*qty))
            .sum::<i64>()
            != i64::from(line.qty_needed)
        {
            return Err(Error::conflict(format!(
                "Pick {} requires a full allocation",
                pick.number
            )));
        }
        let item = |location_id, qty| StockWithdrawal {
            sku_id: line.sku_id,
            location_id,
            qty,
            sku_ref: line.sku_ref.clone(),
        };
        if let Some(location) = staging {
            withdrawals.push(item(location, line.qty_needed));
        } else {
            withdrawals.extend(
                line.allocations
                    .iter()
                    .map(|&(location, qty)| item(location, qty)),
            );
        }
    }
    let first = withdrawals
        .first()
        .ok_or_else(|| Error::conflict(format!("Pick {} has no allocations", pick.number)))?;
    if withdrawals
        .iter()
        .any(|item| item.location_id != first.location_id)
    {
        return Err(Error::conflict(format!(
            "Stage split pick {} at one location before selling it",
            pick.number
        )));
    }
    Ok(withdrawals)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn staging_counts_receipts_by_origin_and_blocks_pending_transfers() {
        let local = Uuid::new_v4();
        let remote = Uuid::new_v4();
        let sku = Uuid::new_v4();
        let pick = KitPick {
            id: Uuid::new_v4(),
            number: "PCK-0001".into(),
            kit_sku_id: None,
            kit_qty: None,
            status: "staged".into(),
            staging_location_id: Some(local),
            invoice_id: None,
            sales_order_line_id: None,
            lines: vec![PickLine {
                sku_id: sku,
                sku_ref: "STAGED-CHAIR".into(),
                qty_needed: 3,
                allocations: vec![(local, 1), (remote, 2)],
            }],
        };
        let mut transfer = StagingTransfer {
            id: Uuid::new_v4(),
            from_location_id: remote,
            to_location_id: local,
            status: "dispatched".into(),
            lines: vec![StagingTransferLine {
                sku_id: sku,
                qty_dispatched: Decimal::from(2),
                qty_received: None,
            }],
        };
        let coverage = staging_coverage(&pick, local, std::slice::from_ref(&transfer)).unwrap();
        assert!(coverage.missing.is_empty());
        assert_eq!(
            coverage.pending.get(&(remote, sku)),
            Some(&Decimal::from(2))
        );
        assert!(withdrawals(&pick, std::slice::from_ref(&transfer)).is_err());

        transfer.status = "received".into();
        transfer.lines[0].qty_received = Some(Decimal::ONE);
        let short = staging_coverage(&pick, local, std::slice::from_ref(&transfer)).unwrap();
        assert_eq!(short.missing.get(&(remote, sku)), Some(&Decimal::ONE));
        assert!(short.pending.is_empty());

        transfer.lines[0].qty_received = Some(Decimal::from(2));
        let planned = withdrawals(&pick, &[transfer]).unwrap();
        assert_eq!(planned.len(), 1);
        assert_eq!((planned[0].location_id, planned[0].qty), (local, 3));
    }
}
