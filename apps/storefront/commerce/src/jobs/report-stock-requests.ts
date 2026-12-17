import { reportStockRequests } from "../stock-requests-report";

export default reportStockRequests;
export const config = { name: "report-stock-requests", schedule: "*/5 * * * *" };
