"""SARS worksheet fields shown by Firstout."""

from __future__ import annotations

from collections import defaultdict
from decimal import Decimal

from app.schemas.bank_import import Vat201Draft, Vat201Field, VatDocument

ZERO = Decimal("0.00")
MANUAL = "Not recorded in Firstout: add by hand if it applies"
AS_FILED = "As filed. This snapshot predates the SARS field breakdown."

# Checked 12 Dec 2026 against the SARS VAT201 form and Guide to Completing the
# VAT201 Return (GEN-ELEC-04-G01 rev. 11, sections 7.6–7.7).
# Field 1 includes VAT. Issued credit-note VAT goes in field 18, as a deduction.
FIELDS = (
    (
        "1",
        "Standard rate (excluding capital goods and/or services and accommodation)",
        "VAT included",
    ),
    ("4", "Output VAT on field 1", None),
    ("1A", "Standard rate (only capital goods and/or services)", MANUAL),
    ("4A", "Output VAT on field 1A", MANUAL),
    ("2", "Zero rate (excluding goods exported)", "Review whether any sales belong in field 2A."),
    ("2A", "Zero rate (only exported goods)", MANUAL),
    ("3", "Exempt and non-supplies", MANUAL),
    (
        "12",
        "Other and imported services",
        "Includes VAT on recorded sales at the former 14% rate. Add other adjustments by hand if applicable.",
    ),
    ("13", "Total output tax", None),
    ("14", "Capital goods and/or services supplied to you", MANUAL),
    ("14A", "Capital goods imported by you", MANUAL),
    (
        "15",
        "Other goods and/or services supplied to you (not capital goods)",
        "Review purchase VAT and move any capital goods or imports to their own fields.",
    ),
    ("15A", "Other goods imported by you (not capital goods)", MANUAL),
    ("18", "Other", "VAT on issued credit notes. Add other adjustments by hand if applicable."),
    ("19", "Total input tax", None),
    ("20", "VAT payable / refundable", None),
)


def document_amounts(document: VatDocument) -> dict[str, Decimal]:
    amounts = {}
    if document.supply_field == "1":
        amounts["1"] = document.amount_ex + document.vat
    elif document.supply_field == "2":
        amounts["2"] = document.amount_ex
    if document.tax_field:
        amounts[document.tax_field] = -document.vat if document.tax_field == "18" else document.vat
    return amounts


def sars_fields(documents: list[VatDocument], purchase_vat: Decimal) -> list[Vat201Field]:
    amounts = defaultdict(lambda: ZERO)
    for document in documents:
        for field, amount in document_amounts(document).items():
            amounts[field] += amount
    amounts["13"] = amounts["4"] + amounts["12"]
    amounts["15"] = purchase_vat
    amounts["19"] = purchase_vat + amounts["18"]
    amounts["20"] = amounts["13"] - amounts["19"]
    return [
        Vat201Field(number=number, label=label, amount=amounts[number].quantize(ZERO), note=note)
        for number, label, note in FIELDS
    ]


def legacy_fields(draft: Vat201Draft) -> list[Vat201Field]:
    return [
        Vat201Field(
            label="Net invoiced sales (excl. VAT)", amount=draft.standard_rated_supplies_ex_vat
        ),
        Vat201Field(label="Output VAT on net invoiced sales", amount=draft.output_tax),
        Vat201Field(label="Input VAT in this worksheet", amount=draft.input_tax),
        Vat201Field(number="20", label="VAT payable / refundable", amount=draft.net_vat_payable),
    ]
