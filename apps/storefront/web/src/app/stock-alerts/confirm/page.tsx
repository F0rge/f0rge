import type { Metadata } from "next";
import { ConfirmStockAlert } from "./confirm-stock-alert";

export const metadata: Metadata = {
  title: "Confirm stock alert",
  referrer: "no-referrer",
  robots: { index: false, follow: false, noarchive: true },
};

export default function ConfirmStockAlertPage() {
  return <ConfirmStockAlert />;
}
