import { chairFinishes, chairPrices, money, type Feature, type Samples } from "./content";
// Connect a buying decision to the visible example. The second landing
// explains a related benefit as the visitor scrolls past the panel.
export function explanation(k: Feature, pickState: Samples) {
  const n = pickState[k] || 0;
  const done = pickState.transfer === 2;
  const transit = pickState.transfer === 1;
  const counted = done ? 16 : 12;
  switch (k) {
    case "catalogue": {
      const finish = chairFinishes[n];
      const price = chairPrices[n];
      return [
        n ? "The finish travels with the order" : "Which chair did they order?",
        n
          ? `Your customer chose ${finish}. The till uses its ${money(price)} price and the warehouse sees the same finish on the packing sheet.`
          : "The same chair comes in three fabrics. Firstout keeps a price and stock count for each, so your team can quote the exact one the customer wants.",
        `A pair in ${finish} costs ${money(price * 2)}. The warehouse sees the same product code as the salesperson, so there’s less chance of sending the wrong fabric.`,
      ];
    }
    case "prices":
      return [
        ["What did we quote?", "Trade pricing at any till", "A special price for this customer"][n],
        [
          "Compare what each customer pays, including VAT. Firstout applies the customer’s rate, so staff can quote without asking a manager.",
          "Including VAT, the decorator pays R8,400 for the pair and saves R1,400 off retail. The agreed rate follows them to checkout.",
          "This decorator negotiated R3,990 per chair including VAT. Firstout remembers the deal for this item and keeps their usual rate on the rest.",
        ][n],
        "The same pricing rules apply to quotes, orders and till sales. Staff can honour a deal without searching through old emails.",
      ];
    case "reorder":
      return [
        ["How much should I buy?", "Avoid buying the same stock twice", "Keep cash free for other stock"][n],
        [
          "You have two cushions left. Firstout checks what’s coming and how your supplier packs them. Here, three packs of six will bring you back above your target.",
          "Six cushions are already on order. Firstout counts those and suggests two more packs instead of three, so you can skip a whole pack.",
          "Twelve are already coming. That puts you above your minimum, so Firstout suggests no new order. You can spend that budget elsewhere.",
        ][n],
        [
          "You choose the minimum stock level and the amount you want on hand. Firstout works out how many whole packs to order.",
          "Your buyer can see which open orders cover part of the gap before committing more money to the supplier.",
          "A low shelf count can be misleading. Including confirmed orders helps you avoid excess stock and the storage space it takes up.",
        ][n],
      ];
    case "purchase":
      return [
        n ? "Ready to sell at Rosebank" : "When can I promise delivery?",
        n
          ? "Rosebank has checked in all six vases. Sales staff can see them in stock, and the buyer can trace the delivery to Clay Studio’s order."
          : "A shipment can arrive before anyone has checked the boxes. Firstout keeps incoming goods separate until your team confirms what arrived.",
        n
          ? "If a supplier queries a delivery, your buyer can check the order, quantity and receiving branch together."
          : "The buyer can follow an order from the supplier to the shelf. Sales staff can tell a customer whether the goods are still on the way.",
      ];
    case "bins":
      return [
        n ? (done ? "Ready for collection" : "Where can I collect today?") : "Can I collect four today?",
        n
          ? done
            ? "Rosebank has all 16 chairs. The four that arrived went into B03, so the team knows exactly where to find them for collection."
            : "Rosebank has 12 chairs, six on shelf B03. Your salesperson can confirm the branch and your picker knows where to start."
          : transit || done
            ? "Sandton has 16 chairs left after sending four to Rosebank. Both branches can see the change before promising stock to the next customer."
            : "Sandton has nine chairs on shelf A04. Your salesperson can say yes to four while the customer is still at the counter, without calling the warehouse.",
        transit
          ? "Four chairs are on the road. Both branches can see them in transit and avoid promising them for immediate collection."
          : done
            ? "You filled the gap at Rosebank with chairs you already owned, without placing another supplier order."
            : "Across branches, staff can check what’s available and where it sits before asking a customer to travel.",
      ];
    case "stocktake":
      return [
        ["Catch a shortage before a sale", "The shelf count checks out", "Did we miss a delivery?"][n],
        [
          `Your team found ${counted - 1} of the ${counted} chairs on record. Firstout flags the difference while the team is there to investigate.`,
          `Your count confirms all ${counted} chairs at Rosebank. The team can move on to the products where the numbers disagree.`,
          "An extra chair could mean a missed receipt or a double count. Firstout shows the difference before you change the stock record.",
        ][n],
        "You can count one category at a time. If chairs keep coming up short, check just that range without recounting the whole shop.",
      ];
    case "transfer":
      return [
        ["Fill an order without buying more", "Can we promise collection yet?", "Enough for the whole order"][
          n
        ],
        [
          "Rosebank needs 16 chairs and has 12. Firstout shows that Sandton can send the other four, saving you a supplier order.",
          "The four chairs are on the road. Both branches can see that, so neither team promises them to a customer standing at the till.",
          "Rosebank now has all 16 chairs. Staff can confirm collection and find the four new arrivals on shelf B03.",
        ][n],
        [
          "Check stock across your business before spending cash on new goods. A nearby branch may already have exactly what you need.",
          "Dispatch and receipt are separate steps. If a delivery is late, staff can see which goods are still on the road.",
          "The business still owns 32 chairs. The transfer put them where customers need them, with a record of what moved.",
        ][n],
      ];
    case "delivery":
      return [
        [
          "Will the right order arrive?",
          "Both items match",
          "One box to load",
          "Your customer wants an update",
          "Did the order arrive?",
        ][n],
        [
          "Your team scans each vase against the order on a phone. A wrong pick is easier to fix at the shelf than at the customer’s door.",
          "Both vases match the order. The packing team can see what’s ready without chasing the person who picked it.",
          "Two vases went into one carton. The driver knows how many boxes to load, which helps prevent part of an order being left behind.",
          "The carton is on the van. Staff can answer a delivery enquiry from the order record without interrupting the driver.",
          "The driver has recorded the delivery. Anyone helping the customer can check the same order to see that the handover is complete.",
        ][n],
        "The order connects the pick list, packed cartons and delivery status. Staff can trace a missing box back to the last completed step.",
      ];
    case "till":
      return [
        ["What happens when I sell one?", "One total for the whole sale", "Your stock count is up to date"][
          n
        ],
        [
          "The till looks up the price from your catalogue. When you complete the sale, Firstout updates stock for the rest of the team.",
          "The till totals both vases with VAT included. The cashier can record the card payment and issue a receipt without retyping the sale.",
          "The receipt shows R1,280 paid and two vases have come out of stock. The next salesperson sees what’s left straight away.",
        ][n],
        "If the customer comes back tomorrow, any cashier can look up the receipt to check what they bought and how much they paid.",
      ];
    case "quote":
      return [
        n ? "Four left for other customers" : "Can you keep two for me?",
        n
          ? "The sales order holds two vases for this customer. Everyone else sees four available, so another cashier can keep selling."
          : "A quote gives a price without reserving stock. When you accept it, you can choose to hold the pair on the new sales order.",
        n
          ? "The agreed price and quantities carry over from the quote. Your team can take payment without entering the sale again."
          : "You can send quotes to several customers while all six vases stay available for sale.",
      ];
    case "layby":
      return [
        n === 3 ? "Ready for collection" : "How much do I still owe?",
        n === 3
          ? "The final payment clears the balance. Any cashier can confirm the table is paid for, even if someone else took the deposit."
          : `The table is held and ${money(1800 - n * 600)} remains to pay. Any cashier can see the deposit, payments and due date when the customer returns.`,
        "Offer customers a way to pay over time. Each payment goes against the same layby, so you can check balances without keeping a separate ledger.",
      ];
    case "returns":
      return [
        n ? "Keep damaged goods off the shelf" : "Make returns easier at the till",
        n
          ? "The customer gets the R850 credit. The damaged lamp stays out of available stock, so nobody sells it to the next shopper."
          : "The original receipt confirms the customer paid R850. Staff can credit that amount and return the lamp to stock if it’s fit to sell.",
        "A credit changes what you owe the customer. Recording the item’s condition also keeps the stock count accurate.",
      ];
    case "match":
      return [
        n ? "The payment checks out" : "Has this customer already paid?",
        n
          ? "The bank deposit and the invoice now point to the same payment. Your team can focus on the deposits that still need an explanation."
          : "A deposit of R1,280 appears on your statement. Firstout lets you match it to the payment on the invoice, so you avoid recording the same money twice.",
        "Two customers can pay the same amount. Checking the reference alongside the amount helps your team credit the right invoice.",
      ];
    case "schedule":
      return [
        n ? "July is already lined up" : "Bill regular customers on time",
        n
          ? "June is invoiced and the next date is 1 July. Your team can see what’s due next without checking last month’s paperwork."
          : "A customer pays R3,600 a month for furniture hire. Save the details once, then review each invoice when it’s due instead of rebuilding it.",
        "The schedule keeps the customer, date and charges together. A colleague can pick up the next billing run without a separate reminder list.",
      ];
    case "period":
      return [
        n ? "May’s figures are protected" : "Keep month-end figures reliable",
        n
          ? "Your team can carry on working in June. If May needs a correction, an authorised person can reopen it and record why."
          : "Once you’ve checked May’s figures, lock the month. That stops a late entry from changing a report you’ve already shared.",
        "You control who can reopen a closed month. If the numbers change, the recorded reason helps your team understand why.",
      ];
    case "reports":
      return [
        ["What needs reordering?", "Where is my cash tied up?", "What’s selling fastest?"][n],
        [
          "Firstout flags these cushions while there are still two on the shelf. Your buyer can check incoming orders before you run out.",
          "You have R48,000 tied up in Cove chairs at cost. Compare that with how quickly they sell before you commit to another shipment.",
          "Customers bought 42 vases in June, more than any other item shown. That gives your buyer a starting point for the next order.",
        ][n],
        "Sales tell you what customers want. Stock value shows how much you’ve invested. Looking at both helps you decide which lines deserve more budget.",
      ];
  }
}
