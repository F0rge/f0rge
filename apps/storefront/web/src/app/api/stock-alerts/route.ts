import type { NextRequest } from "next/server";
import { stockAlertRequest } from "@/lib/stock-alert-request";

export function POST(request: NextRequest) {
  return stockAlertRequest(request, "subscribe");
}
