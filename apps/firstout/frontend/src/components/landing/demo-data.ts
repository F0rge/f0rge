// Stable indices for the demo views, sidebar groups and guided tour.
export const demoArea = {
  home: 0,
  catalogue: 1,
  purchaseOrders: 2,
  stock: 3,
  picks: 4,
  till: 5,
  salesOrders: 6,
  reconciliation: 7,
} as const;

export const views = [
  null,
  [
    "Catalogue",
    "catalogue",
    "Explore finishes",
    ["SKU", "Product", "Finish", "Retail"],
    ["VAS–01", "Stoneware vase", "Chalk Stone", "R640"],
    ["COV–01", "Cove lounge chair", "Oat Bouclé", "R4,900"],
    ["COV–02", "Cove lounge chair", "Sage Velvet", "R5,200"],
    ["LUN–01", "Luna table lamp", "Brass Metal", "R850"],
  ],
  [
    "Purchase orders",
    "purchase",
    "Receive a delivery",
    ["Order", "Supplier", "Units", "Status"],
    ["PO–0084", "Clay Studio", 6, "Received"],
    ["PO–0085", "Field Lighting", 24, "Open"],
    ["PO–0086", "Oak Workshop", 8, "Open"],
    ["PO–0087", "Woven Home", 12, "On water"],
  ],
  [
    "Stock on hand",
    "bins",
    "Find stock by bin",
    ["Product", "On hand", "Held", "Available", "On order"],
    ["Cove lounge chair", 32, 8, 32, 12],
    ["Luna table lamp", 56, 3, 56, 24],
    ["Mesa coffee table", 10, 4, 10, 8],
    ["Stoneware vase", 4, 2, 4, 0],
  ],
  [
    "Picks",
    "delivery",
    "Pick and pack",
    ["Pick", "Order", "Items", "Status"],
    ["PK–0124", "SO–1042", "2 vases", "Packed"],
    ["PK–0125", "SO–1043", "1 lamp", "Picking"],
    ["PK–0126", "SO–1044", "1 chair", "Picked"],
    ["PK–0127", "SO–1045", "1 table", "Open"],
  ],
  [
    "Till sales",
    "till",
    "Try a till sale",
    ["Receipt", "Items", "Tender", "Total"],
    ["T–0518", "Luna table lamp", "Card", "R850"],
    ["T–0519", "Cove lounge chair", "Card", "R4,900"],
    ["T–0520", "Stoneware vase", "Cash", "R640"],
    ["T–0521", "Mesa coffee table", "Card", "R2,250"],
  ],
  [
    "Sales orders",
    "quote",
    "Turn a quote into an order",
    ["Order", "Product", "Total", "Status"],
    ["SO–1042", "Stoneware vase × 2", "R1,280", "Paid"],
    ["SO–1043", "Luna table lamp", "R850", "Due"],
    ["SO–1044", "Cove lounge chair", "R4,900", "Paid"],
    ["SO–1045", "Mesa coffee table", "R2,250", "Due"],
  ],
  [
    "Bank reconciliation",
    "match",
    "Match a bank payment",
    ["Reference", "Statement line", "Amount", "Status"],
    ["INV–1042", "Deposit", "R1,280", "Matched"],
    ["INV–1043", "Deposit", "R850", "Unmatched"],
    ["BILL–037", "Payment", "−R3,600", "Unmatched"],
    ["INV–1044", "Deposit", "R4,900", "Matched"],
  ],
] as const;
export const locations = ["All locations", "Sandton", "Rosebank"];
export const steps = [
  [
    demoArea.catalogue,
    "buying",
    "One price everyone can quote",
    "A customer calls about two chalk vases. The shop and the warehouse use the same product code, and the salesperson can quote R640 each straight away.",
    0,
  ],
  [
    demoArea.purchaseOrders,
    "buying",
    "See what actually arrived",
    "Rosebank received six vases from Clay Studio. Your buyer can trace the delivery to the supplier order, and the shop knows the vases are ready to sell.",
    0,
  ],
  [
    demoArea.stock,
    "warehouse",
    "Keep a promise to a customer",
    "The customer accepts the quote. You create a sales order and reserve two vases. The next cashier sees four still available to sell.",
    3,
  ],
  [
    demoArea.salesOrders,
    "selling",
    "Take payment for the pair",
    "The customer pays R1,280. The order shows the payment, so a colleague can confirm it without tracking down the person who made the sale.",
    0,
  ],
  [
    demoArea.picks,
    "warehouse",
    "Give the warehouse the same order",
    "The team has packed the two vases against the sales order. If the customer calls, the shop can check progress without phoning the warehouse.",
    0,
  ],
  [
    demoArea.reconciliation,
    "books",
    "Check the money reached the bank",
    "Accounts matched the R1,280 deposit to the recorded payment. You can trace the sale from the shelf to the bank without entering the payment twice.",
    0,
  ],
] as const;
export const groups = [
  ["Home", "Home", demoArea.home],
  ["Till", "Money", demoArea.till],
  [
    "Sell",
    "Tag",
    [
      ["Quotes", "quote"],
      ["Orders", demoArea.salesOrders],
      ["Laybys", "layby"],
      ["Returns", "returns"],
    ],
  ],
  [
    "Products",
    "Catalog",
    [
      ["Catalogue", demoArea.catalogue],
      ["Price lists", "prices"],
    ],
  ],
  [
    "Buy",
    "ShoppingCart",
    [
      ["Reorder", "reorder"],
      ["Purchase orders", demoArea.purchaseOrders],
    ],
  ],
  [
    "Warehouse",
    "DeliveryTruck",
    [
      ["Receive", "purchase"],
      ["Transfers", "transfer"],
      ["Picks", demoArea.picks],
      ["Deliveries", "delivery"],
    ],
  ],
  [
    "Stock",
    "InventoryManagement",
    [
      ["Stock on hand", demoArea.stock],
      ["Stock by bin", "bins"],
      ["Stocktakes", "stocktake"],
    ],
  ],
  [
    "Books",
    "Finance",
    [
      ["Bank reconciliation", demoArea.reconciliation],
      ["Repeating invoices", "schedule"],
      ["Books periods", "period"],
    ],
  ],
  [
    "Reports",
    "ChartLine",
    [
      ["Sales", "salesReport"],
      ["Stock", "stockReport"],
    ],
  ],
  ["Admin", "Settings", "teams"],
] as const;
export const parentOf = views.map((_, area) =>
  groups.findIndex(([, , link]) =>
    typeof link === "object" ? link.some(([, destination]) => destination === area) : link === area,
  ),
);
export const detailText = [
  "",
  "Find products, manage pricing and print barcode labels.",
  "Check quantities and follow orders from the supplier to receipt.",
  "Every SKU in one list. Held stock has already left the on-hand count.",
  "Review the items to pick for each sales order.",
  "Select products to add them to the current sale.",
  "Track customer orders and payments.",
  "Review statement lines and match them to recorded payments.",
];
export const products = [
  ["Stoneware vase", "VAS–01", 640],
  ["Luna table lamp", "LUN–01", 850],
  ["Cove lounge chair", "COV–01", 4900],
  ["Mesa coffee table", "MES–01", 2250],
] as const;
