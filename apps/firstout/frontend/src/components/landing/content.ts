export const chapters = [
  [
    "buying",
    "Buying",
    "Catalogue & purchasing",
    "ShoppingBag",
    "Buy what you need.",
    [
      [
        "catalogue",
        "Catalogue",
        "Keep every size, colour and finish in one catalogue. Your buyer, cashier and warehouse team all work from the same product details.",
      ],
      [
        "prices",
        "Customer pricing",
        "Set your retail prices, trade rates and individual deals once. Firstout applies the right price from the first quote to the final sale.",
      ],
      [
        "reorder",
        "Reorder suggestions",
        "Decide which lines to replenish before they sell out. Firstout suggests quantities based on current stock, open orders and supplier pack sizes.",
      ],
      [
        "purchase",
        "Purchase orders",
        "See what you ordered, what’s on the way and what each branch received. If a delivery is short, you have the original order to hand.",
      ],
    ],
  ],
  [
    "warehouse",
    "Stock",
    "Stock & warehouse",
    "InventoryManagement",
    "Know where every item is.",
    [
      [
        "bins",
        "Locations & bins",
        "Check what’s available across all your shops and warehouses, right down to the shelf. Give customers a collection point while they’re still on the phone.",
      ],
      [
        "stocktake",
        "Stocktakes",
        "Count a single product category or a whole branch. Firstout shows where the count differs from your records so you know what to check.",
      ],
      [
        "transfer",
        "Branch transfers",
        "Move stock from a branch with spare units to one that needs them. Both teams can see what’s been sent, what’s in transit and what’s arrived.",
      ],
      [
        "delivery",
        "Picking & delivery",
        "Follow each order from the shelf to the customer’s door. Staff can check items, pack cartons and record deliveries on a phone.",
      ],
    ],
  ],
  [
    "selling",
    "Sales",
    "Till & sales",
    "ShoppingCart",
    "Sell on your customer’s terms.",
    [
      [
        "till",
        "Point of sale",
        "Scan products, find a customer and take a cash or card payment. Every completed sale updates your stock, so there’s no separate count to enter.",
      ],
      [
        "quote",
        "Quotes & orders",
        "Turn an accepted quote into a sales order without retyping prices or quantities. Choose whether to set stock aside for the customer when you create the order.",
      ],
      [
        "layby",
        "Laybys",
        "Let customers pay in instalments. Firstout keeps their goods on hold and shows every cashier what’s been paid, what’s due and when.",
      ],
      [
        "returns",
        "Returns & credits",
        "Find the original sale, credit the customer and decide whether the item can go back on the shelf. Your till and stock records stay in step.",
      ],
    ],
  ],
  [
    "books",
    "Books",
    "Books & reports",
    "Wallet",
    "Know what’s paid and what’s due.",
    [
      [
        "match",
        "Bank reconciliation",
        "Import a bank statement and match deposits to recorded payments. See which transactions still need checking without comparing two lists by hand.",
      ],
      [
        "schedule",
        "Repeating invoices",
        "Save the customer, billing date and charges for regular work. Your team can see which invoices are due and review them before billing.",
      ],
      [
        "period",
        "Period locks",
        "Protect reports you’ve already signed off. Lock a completed month while the team carries on with current sales and purchases.",
      ],
      [
        "reports",
        "Stock alerts & reports",
        "See what’s selling, what’s running low and how much money you have in stock. Compare branches and export the figures for your next buying decision.",
      ],
    ],
  ],
] as const;
export type Chapter = (typeof chapters)[number][0];
export type Feature = (typeof chapters)[number][5][number][0];
export type Samples = Partial<Record<Feature, number>>;
export const chairFinishes = ["Oat Bouclé", "Sage Velvet", "Clay Linen"] as const;
export const chairPrices = [4900, 5200, 4650] as const;
export const money = (n: number) => "R" + n.toLocaleString("en-US");
export const actors = { buying: "fern", warehouse: "hugo", selling: "volt", books: "nova" } as const;
export const shortLabels = {
  catalogue: "Catalogue",
  prices: "Pricing",
  reorder: "Reorders",
  purchase: "Purchasing",
  bins: "Stock by bin",
  stocktake: "Stocktakes",
  transfer: "Transfers",
  delivery: "Deliveries",
  till: "Till sales",
  quote: "Quotes",
  layby: "Laybys",
  returns: "Returns",
  match: "Bank matching",
  schedule: "Invoices",
  period: "Period locks",
  reports: "Reports",
};
export const sectionPath = {
  catalogue: ["Products", "Catalogue"],
  prices: ["Products", "Price lists"],
  reorder: ["Buy", "Reorder"],
  purchase: ["Buy", "Purchase orders"],
  bins: ["Stock", "Stock by bin"],
  stocktake: ["Stock", "Stocktakes"],
  transfer: ["Warehouse", "Transfers"],
  delivery: ["Warehouse", "Deliveries"],
  till: ["Till", "Current sale"],
  quote: ["Sell", "Quotes"],
  layby: ["Sell", "Laybys"],
  returns: ["Sell", "Returns"],
  match: ["Books", "Bank reconciliation"],
  schedule: ["Books", "Repeating invoices"],
  period: ["Books", "Books periods"],
  reports: ["Reports", "Stock"],
};
export const team = [
  ["Buyer", ["Edit the catalogue", "Raise purchase orders", "See inventory unit costs", "Record till sales"]],
  [
    "Warehouse",
    ["Receive stock", "Transfer between locations", "Manage deliveries", "See inventory unit costs"],
  ],
  ["Till", ["Make a sale", "Open a layby", "Create customer quotes", "Post manual journals"]],
  ["Books", ["Record supplier bills", "Post manual journals", "Manage refunds", "Transfer stock"]],
] as const;
export const faqs = [
  [
    "Can I keep my existing product list?",
    "Yes. Import your list from a CSV file, including opening stock for each location. You can review the rows before importing them, so your team can catch mistakes without retyping the whole catalogue.",
  ],
  [
    "Can staff see stock at another branch?",
    "Yes. They can check which branch has an item, how many are available to sell and where to find them. Firstout accounts for reservations and open baskets so staff can tell customers what’s still available.",
  ],
  [
    "Will the till remember our trade prices?",
    "Yes. Give a customer a trade rate or agree a price for particular products. Firstout uses the agreed price where there is one, then the customer’s rate, then retail. The same rules apply to quotes, orders, laybys and till sales.",
  ],
  [
    "Can my warehouse team use their phones?",
    "Yes. Staff can receive goods, count stock, transfer items and scan products against an order on a phone. They can also record packing, loading and delivery, so the shop can answer customer enquiries.",
  ],
  [
    "Do I have to enter sales again for my accounts?",
    "Firstout creates the bookkeeping entries for invoices, supplier bills, credit notes and recorded payments. You can import your bank statement, match payments and review anything left over.",
  ],
  [
    "What can I share with my accountant?",
    "Firstout includes a trial balance, a profit and loss statement and a balance sheet. You can also export stock values by location, stock ageing, sales by product and sales VAT totals as CSV files.",
  ],
] as const;
export const roleAdvice = [
  "Your buyer can see costs and place supplier orders. You can keep permission to take payments with the till team.",
  "Warehouse staff can receive and move goods without seeing unit costs on inventory and transfer records.",
  "Cashiers can open laybys and collect payments. You can leave manual journal posting to your accounts team.",
  "Accounts can credit a customer for a return. You can leave stock movements to the team that inspects the goods.",
];
export const answers = [
  [
    "Your team can keep familiar product codes. Each finish has its own price and stock count from the start.",
    "catalogue",
    "See the catalogue",
  ],
  [
    "A salesperson can confirm where an item is available before a customer makes the trip.",
    "bins",
    "Compare branches",
  ],
  [
    "The till uses the same agreed price as the quote, even when a different person handles checkout.",
    "prices",
    "Compare prices",
  ],
  [
    "A phone scan lets your team check the order while the goods are still on the shelf.",
    "delivery",
    "Follow a delivery",
  ],
  [
    "Your team can see which payments match the bank and investigate only the ones that need attention.",
    "match",
    "See payment matching",
  ],
  [
    "Compare what sells with how much cash is sitting on the shelf before you commit to another shipment.",
    "reports",
    "Explore reports",
  ],
] as const;
