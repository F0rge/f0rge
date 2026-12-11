from __future__ import annotations

import csv
import io
from decimal import Decimal

from reportlab.lib.pagesizes import A4
from reportlab.lib.units import mm
from reportlab.pdfgen import canvas

from app.schemas.bank_import import VAT201_WORKSHEET_GUIDANCE, Vat201Draft

WORKSHEET_TITLE = "VAT201 worksheet"


def _worksheet_rows(draft: Vat201Draft) -> tuple[tuple[str, Decimal], ...]:
    return (
        ("Net invoiced sales (excl. VAT)", draft.standard_rated_supplies_ex_vat),
        ("Output VAT on net invoiced sales", draft.output_tax),
        ("Input VAT in this worksheet", draft.input_tax),
        ("Worksheet VAT balance", draft.net_vat_payable),
    )


def build_vat201_csv(draft: Vat201Draft) -> bytes:
    buffer = io.StringIO()
    writer = csv.writer(buffer)
    writer.writerow([WORKSHEET_TITLE])
    writer.writerow(["Period from", draft.period_from.isoformat()])
    writer.writerow(["Period to", draft.period_to.isoformat()])
    writer.writerow(["Vendor", draft.vendor_name])
    writer.writerow(["VAT number", draft.vendor_vat_number])
    writer.writerow([])
    writer.writerow(["Description", "Amount (ZAR)"])
    writer.writerows((label, f"{amount:.2f}") for label, amount in _worksheet_rows(draft))
    writer.writerow([])
    writer.writerow(["Invoices in period", draft.invoice_count])
    writer.writerow(["Credit notes in period", draft.credit_note_count])
    writer.writerow([])
    writer.writerow([VAT201_WORKSHEET_GUIDANCE])
    return buffer.getvalue().encode("utf-8")


def build_vat201_pdf(draft: Vat201Draft) -> bytes:
    buffer = io.BytesIO()
    pdf = canvas.Canvas(buffer, pagesize=A4)
    width, height = A4
    y = height - 25 * mm

    pdf.setFont("Helvetica-Bold", 16)
    pdf.drawString(25 * mm, y, WORKSHEET_TITLE)
    y -= 8 * mm
    pdf.setFont("Helvetica", 9)
    pdf.drawString(25 * mm, y, VAT201_WORKSHEET_GUIDANCE)
    y -= 12 * mm

    pdf.setFont("Helvetica", 10)
    pdf.drawString(25 * mm, y, f"Period: {draft.period_from} to {draft.period_to}")
    y -= 6 * mm
    pdf.drawString(25 * mm, y, f"Vendor: {draft.vendor_name}  VAT: {draft.vendor_vat_number}")
    y -= 12 * mm

    pdf.setFont("Helvetica-Bold", 10)
    pdf.drawString(25 * mm, y, "Description")
    pdf.drawRightString(width - 25 * mm, y, "Amount (ZAR)")
    y -= 8 * mm
    pdf.setFont("Helvetica", 10)
    for label, amount in _worksheet_rows(draft):
        pdf.drawString(25 * mm, y, label)
        pdf.drawRightString(width - 25 * mm, y, f"{amount:.2f}")
        y -= 6 * mm

    y -= 8 * mm
    pdf.drawString(
        25 * mm, y, f"Invoices: {draft.invoice_count}  Credit notes: {draft.credit_note_count}"
    )
    pdf.showPage()
    pdf.save()
    return buffer.getvalue()
