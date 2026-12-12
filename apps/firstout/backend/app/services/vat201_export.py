from __future__ import annotations

import io
from collections import defaultdict
from xml.sax.saxutils import escape

from reportlab.lib import colors
from reportlab.lib.pagesizes import A4
from reportlab.lib.styles import getSampleStyleSheet
from reportlab.lib.units import mm
from reportlab.platypus import Paragraph, SimpleDocTemplate, Spacer, Table, TableStyle

from app.schemas.bank_import import VAT201_WORKSHEET_GUIDANCE, Vat201Draft
from app.services.csv_export import csv_writer
from app.services.vat201_fields import document_amounts

WORKSHEET_TITLE = "VAT201 worksheet"


def _worksheet_rows(draft: Vat201Draft) -> list[list[str]]:
    late_rows = defaultdict(list)
    for item in draft.late_items:
        label = f"Late item {item.number} ({item.date})"
        period = f"From {item.source_from} to {item.source_to}"
        amounts = document_amounts(item)
        if not amounts:
            late_rows[""].append(["", label, f"{item.vat:.2f}", period + ". VAT as filed"])
        for number, amount in amounts.items():
            late_rows[number].append([number, label, f"{amount:.2f}", period])

    if draft.control:
        for item in draft.control.late_purchases:
            reference = item.number or item.memo or "Purchase VAT"
            late_rows["15"].append(
                [
                    "15",
                    f"Late item {reference} ({item.date})",
                    f"{item.amount:.2f}",
                    f"From {item.source_from} to {item.source_to}",
                ]
            )

    rows = []
    for field in draft.fields:
        number = field.number or ""
        rows.append([number, field.label, f"{field.amount:.2f}", field.note or ""])
        if number:
            rows.extend(late_rows[number])
    rows.extend(late_rows[""])
    return rows


def build_vat201_csv(draft: Vat201Draft) -> bytes:
    buffer = io.StringIO()
    writer = csv_writer(buffer)
    writer.writerow([WORKSHEET_TITLE])
    writer.writerow(["Period from", draft.period_from.isoformat()])
    writer.writerow(["Period to", draft.period_to.isoformat()])
    writer.writerow(["Vendor", draft.vendor_name])
    writer.writerow(["VAT number", draft.vendor_vat_number])
    if draft.field_note:
        writer.writerow([draft.field_note])
    writer.writerow([])
    writer.writerow(["SARS field", "Description", "Amount (ZAR)", "Note"])
    writer.writerows(_worksheet_rows(draft))
    writer.writerow([])
    writer.writerow(["Invoices in period", draft.invoice_count])
    writer.writerow(["Credit notes in period", draft.credit_note_count])
    writer.writerow([])
    writer.writerow([VAT201_WORKSHEET_GUIDANCE])
    return buffer.getvalue().encode("utf-8")


def build_vat201_pdf(draft: Vat201Draft) -> bytes:
    buffer = io.BytesIO()
    pdf = SimpleDocTemplate(
        buffer, pagesize=A4, leftMargin=20 * mm, rightMargin=20 * mm, topMargin=20 * mm
    )
    styles = getSampleStyleSheet()
    body = styles["BodyText"]
    story = [
        Paragraph(WORKSHEET_TITLE, styles["Heading1"]),
        Paragraph(VAT201_WORKSHEET_GUIDANCE, body),
        Paragraph(f"Period: {draft.period_from} to {draft.period_to}", body),
        Paragraph(
            f"Vendor: {escape(draft.vendor_name)} &nbsp; VAT: {escape(draft.vendor_vat_number)}",
            body,
        ),
    ]
    if draft.field_note:
        story.append(Paragraph(escape(draft.field_note), body))
    rows = [["SARS field", "Description", "Amount (ZAR)"]]
    for number, label, amount, note in _worksheet_rows(draft):
        description = escape(label)
        if note:
            description += f"<br/><font size='8'>{escape(note)}</font>"
        rows.append([number, Paragraph(description, body), amount])
    table = Table(rows, colWidths=(60, pdf.width - 155, 95), repeatRows=1)
    table.setStyle(
        TableStyle(
            [
                ("FONTNAME", (0, 0), (-1, 0), "Helvetica-Bold"),
                ("ALIGN", (-1, 0), (-1, -1), "RIGHT"),
                ("VALIGN", (0, 0), (-1, -1), "TOP"),
                ("LINEBELOW", (0, 0), (-1, 0), 0.5, colors.black),
            ]
        )
    )
    story.extend(
        [
            Spacer(1, 8),
            table,
            Paragraph(
                f"Invoices: {draft.invoice_count} &nbsp; Credit notes: {draft.credit_note_count}",
                body,
            ),
        ]
    )
    pdf.build(story)
    return buffer.getvalue()
