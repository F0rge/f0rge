import { dispatchStockAlerts } from "../stock-alerts";

export default dispatchStockAlerts;
export const config = { name: "dispatch-stock-alerts", schedule: "* * * * *" };
