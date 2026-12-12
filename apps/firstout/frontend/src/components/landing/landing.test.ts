import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, it, expect } from "vitest";
import { chapters, answers, faqs, team, roleAdvice } from "./content";
import { explanation } from "./tips";
import { Sample, updateSample, stockByBin } from "./examples";
import { demoArea, groups, parentOf } from "./demo-data";
import { recordRows } from "./workspace";
import { isLanding } from "./route";
import LandingPage from "./landing-page";
import { BrandCube } from "../firstout-mark";

describe("Firstout landing boundary", () => {
  it.each(["firstout.co.za", "www.firstout.co.za", "localhost", "127.0.0.1"])(
    "limits %s to signed-out root visits",
    (host) => {
      expect(isLanding("/", host, false)).toBe(true);
      expect(isLanding("/", host, true)).toBe(false);
      for (const path of [
        "/trade",
        "/trade/login",
        "/sign-up",
        "/clerk-login",
        "/catalogue",
        "/onboarding",
      ]) {
        expect(isLanding(path, host, false)).toBe(false);
      }
    },
  );
  it.each(["app.firstout.co.za", "shop.app.firstout.co.za", "firstout.co.za.invalid", ""])(
    "preserves authentication on %s",
    (host) => {
      expect(isLanding("/", host, false)).toBe(false);
    },
  );
});

describe("Public examples", () => {
  it("maps each sample view to its sidebar section", () => {
    for (const area of Object.values(demoArea)) expect(parentOf[area]).toBeGreaterThanOrEqual(0);
    expect(groups[parentOf[demoArea.stock]][0]).toBe("Stock");
    expect(groups[parentOf[demoArea.salesOrders]][0]).toBe("Sell");
  });

  it("renders a labelled sample workspace with app sign-in and signup links", () => {
    const page = renderToStaticMarkup(createElement(LandingPage));
    expect(page).toContain("Sample data");
    expect(page).toContain('href="https://app.firstout.co.za/clerk-login"');
    expect(page).toContain('href="https://app.firstout.co.za/sign-up"');
    expect(page).toContain('id="tag"');
    expect(page).toContain('id="receipt"');
  });

  it("uses the landing page cube for the demo Home button", () => {
    const page = renderToStaticMarkup(createElement(LandingPage));
    const home = page.split('aria-label="Firstout home in demo"')[1]?.split("</button>")[0];
    expect(home).toContain(renderToStaticMarkup(createElement(BrandCube)));
    expect(home).not.toContain("mark-on-dark.png");
  });

  it("opens on the interactive Performance Home without a staff session or live stock links", () => {
    const page = renderToStaticMarkup(createElement(LandingPage));
    for (const label of [
      "Business overview", "Net sales over time", "Gross margin", "Invoiced by category",
      "Order and layby locations", "Review stock", "Daily operations", "Export daily figures as CSV",
    ]) expect(page).toContain(label);
    expect(page).toContain('aria-label="Low stock"');
    expect(page).toContain("Product code LIN–03");
    expect(page).not.toContain("TODAY’S BRIEFING");
    expect(page).not.toContain('href="/catalogue/');
    expect(page).not.toContain("/api/v1/");
  });

  it("offers a guided example for every feature and links FAQs to those examples", () => {
    const topics = chapters.flatMap((chapter) => chapter[5].map((example) => example[0]));
    expect(new Set(topics).size).toBe(16);
    for (const key of topics) {
      const tips = explanation(key, {});
      expect(tips).toHaveLength(3);
      for (const tip of tips) expect(tip.length).toBeGreaterThan(0);
    }
    expect(answers.length).toBe(faqs.length);
    for (const [, key] of answers) expect(topics).toContain(key);
  });
  function sample(feature: "quote" | "prices", step: number) {
    return renderToStaticMarkup(
      createElement(Sample, {
        feature,
        samples: { [feature]: step },
        choose: () => undefined,
        viewBins: () => undefined,
      }),
    );
  }
  it("reserves stock on the accepted sales order only", () => {
    const quote = sample("quote", 0);
    expect(quote).toContain("QT–0351");
    expect(quote).toContain("Accept &amp; hold 2");
    expect(quote).toContain("<small>Held</small><b>0</b>");
    expect(quote).toContain("<small>Available</small><b>6</b>");
    const order = sample("quote", 1);
    expect(order).toContain("Sales order");
    expect(order).toContain("SO–1042");
    expect(order).toContain("<small>Held</small><b>2</b>");
    expect(order).toContain("<small>Available</small><b>4</b>");
    expect(order).toContain("Reset example");
  });
  it("compares customer rates and totals on the same VAT-inclusive basis", () => {
    for (const [step, unit, total] of [
      [0, "R4,900", "R9,800"],
      [1, "R4,200", "R8,400"],
      [2, "R3,990", "R7,980"],
    ] as const) {
      const quote = sample("prices", step);
      expect(quote).toContain("Unit price incl. VAT</span><b>" + unit + "</b>");
      expect(quote).toContain("Total incl. VAT</span><b>" + total + "</b>");
    }
    expect(explanation("prices", { prices: 1 })[1]).toContain("R1,400");
  });
  it("limits the example restrictions to inventory costs and posting privileges", () => {
    expect(team[1][1][3]).toBe("See inventory unit costs");
    expect(roleAdvice[1]).toContain("inventory and transfer records");
    expect(team[2][1][3]).toBe("Post manual journals");
    expect(roleAdvice[2]).toContain("manual journal posting");
  });
  it("does not subtract held stock twice in the tour or during transfers", () => {
    const rows = recordRows(demoArea.stock, 0);
    expect(rows[3].r).toEqual(["Stoneware vase", 4, 2, 4, 0]);
    for (const step of [0, 1, 2]) {
      const expected = step === 1 ? 28 : 32;
      expect(recordRows(demoArea.stock, step)[0].r).toEqual(["Cove lounge chair", expected, 8, expected, 12]);
    }
  });
  it("removes four items from the sending branch until receipt, and resets the count for the new expected quantity", () => {
    const count = (branch: number, step?: number) => stockByBin(branch, step).reduce((a, b) => a + b, 0);
    expect([count(0), count(1)]).toEqual([20, 12]);
    const sent = updateSample({ stocktake: 2, till: 1 }, "transfer", 1);
    expect([count(0, sent.transfer), count(1, sent.transfer)]).toEqual([16, 12]);
    const received = updateSample(sent, "transfer", 2);
    expect([count(0, received.transfer), count(1, received.transfer)]).toEqual([16, 16]);
    expect(received).toMatchObject({ stocktake: 0, bins: 1, till: 1 });
    const reset = updateSample(received, "transfer", 0);
    expect([count(0, reset.transfer), count(1, reset.transfer)]).toEqual([20, 12]);
  });
});
