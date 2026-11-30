"use client";

import { Button, Stack } from "@carbon/react";
import { useSearchParams } from "next/navigation";
import { Suspense } from "react";

import { InboundOrderLines, InboundOrderSummary, inboundOrdersAdapter } from "@/components/inbound-orders";
import { RecordWorkspace } from "@/components/record-workspace";
import { canReceive, type WorkspaceInboundOrderRow } from "@/lib/api";
import { useAuth } from "@/lib/auth";
import { workspaceIdentity } from "@/lib/record-workspace";
import { receiveState, stockOnOrderHref } from "@/lib/warehouse";

function TransitContent() {
  const { user } = useAuth();
  const viewingReceived = useSearchParams().get("lifecycle") === "archived";
  const adapter = inboundOrdersAdapter({
    title: "Transit",
    description: "Purchase orders on water or landed, awaiting receive. On-order stock is not sellable.",
    viewingReceived,
  });
  return (
    <RecordWorkspace<WorkspaceInboundOrderRow>
      adapter={adapter}
      headerActions={<Button kind="tertiary" href={stockOnOrderHref()}>Stock on hand</Button>}
      renderDetails={(item) => (
        <Stack gap={5}>
          <InboundOrderSummary order={item} />
          <InboundOrderLines id={item.id} />
          <Stack gap={3} orientation="horizontal">
            {receiveState(item) === "ready" && canReceive(user) ? (
              <Button size="sm" href={`/receive?record=${item.id}`}>Receive</Button>
            ) : null}
            <Button kind="tertiary" size="sm" href={`/purchase-orders/${item.id}`}>Open purchase order</Button>
          </Stack>
        </Stack>
      )}
    />
  );
}

export default function TransitPage() {
  const { user } = useAuth();
  return (
    <Suspense>
      <TransitContent key={workspaceIdentity(user)} />
    </Suspense>
  );
}
