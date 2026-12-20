import type { MedusaContainer } from "@medusajs/framework/types";
import { catalogueSyncSchedule } from "../firstout-catalogue-webhook";
import { syncFirstout } from "../sync-firstout";

export default async function syncFirstoutJob(container: MedusaContainer) {
  await syncFirstout(container);
}

export const config = {
  name: "sync-firstout-products",
  schedule: catalogueSyncSchedule(process.env),
};
