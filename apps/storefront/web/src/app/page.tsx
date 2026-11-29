import type { Metadata } from "next";
import Link from "next/link";
import { Clock, Mail, MapPin, Phone } from "lucide-react";
import { Accordion, AccordionContent, AccordionItem, AccordionTrigger } from "@f0rge/ui";
import { StorefrontMotion } from "@/components/storefront-motion";
import { ProductCard } from "@/components/product-card";
import { CategoryTiles } from "@/components/category-tiles";
import { HomepageHero, type FeaturedPiece } from "@/components/homepage-hero";
import { COLLECTION_ADDRESS, DELIVERY_DESCRIPTION } from "@/lib/checkout-fulfillment";
import { homepageStructuredData } from "@/lib/homepage-structured-data";
import { listStoreProducts, listedPiece, productPath, type StoreProduct } from "@/lib/medusa";
import { POLICY_DRAFT_NOTICE, RETURNS_SUMMARY, currentCustomerPolicies } from "@/lib/customer-policies";
import { SHOWROOM } from "@/lib/showroom";
import { variantHref } from "@/lib/shop-filters";
import { publicPageMetadata } from "@/lib/storefront-metadata";

export const dynamic = "force-dynamic";

const delphineRoomImage = {
  url: "/merchandising/homepage/delphine-room.webp",
  alt: "Delphine sectional with timber side tables in a panelled living room",
  width: 1340,
  height: 893,
};

export const metadata: Metadata = publicPageMetadata({
  title: "DasKasas | Sofas, Dining Tables & Bedroom Furniture",
  absoluteTitle: true,
  description: "Shop sofas, armchairs, dining tables, beds and coffee tables online at DasKasas.",
  path: "/",
  image: delphineRoomImage,
});

const featuredPieces: Omit<FeaturedPiece, "href">[] = [
  {
    sku: "P20254PC6",
    name: "Delphine Sofa",
    room: { src: delphineRoomImage.url, alt: delphineRoomImage.alt },
    studio: {
      src: "/merchandising/homepage/delphine-studio.webp",
      alt: "Delphine Sofa with timber side tables in the studio",
    },
  },
  {
    sku: "P62129X2",
    name: "Alexa Dining Chair",
    room: {
      src: "/merchandising/homepage/alexa-room.webp",
      alt: "Alexa Dining Chair in Navy Velvet next to a dining table",
    },
    studio: {
      src: "/merchandising/homepage/alexa-studio.webp",
      alt: "Alexa Dining Chair in Navy Velvet in the studio",
    },
  },
  {
    sku: "P20305",
    name: "Swank Chair",
    room: {
      src: "/merchandising/homepage/swank-room.webp",
      alt: "Swank Chair in Sand Fabric beside a sunlit window",
    },
    studio: {
      src: "/merchandising/homepage/swank-studio.webp",
      alt: "Swank Chair in Sand Fabric in the studio",
    },
  },
];

function availableFeaturedPieces(products: StoreProduct[]): FeaturedPiece[] {
  const linksBySku = new Map<string, string>();
  for (const product of products) {
    const href = productPath(product);
    for (const variant of product.variants) {
      if (variant.sku) {
        linksBySku.set(variant.sku, product.variants.length === 1 ? href : variantHref(href, variant.id));
      }
    }
  }

  return featuredPieces.flatMap((piece) => {
    const href = linksBySku.get(piece.sku);
    return href ? [{ ...piece, href }] : [];
  });
}

const faqs: { question: string; answer: string; returnPolicy?: true }[] = [
  {
    question: "Where is your showroom?",
    answer: `${SHOWROOM.address}. ${SHOWROOM.note} We are open ${SHOWROOM.hours.map((row) => `${row.days} ${row.time}`).join(", ")}.`,
  },
  {
    question: "Do you deliver?",
    answer: DELIVERY_DESCRIPTION,
  },
  {
    question: "Where can I collect my order?",
    answer: `Choose free collection at checkout. We’ll contact you when your order is ready to collect by appointment at ${COLLECTION_ADDRESS}.`,
  },
  {
    question: "Do I need an account to order?",
    answer: "No. You can check out as a guest.",
  },
  {
    question: "Can I return a piece?",
    answer: [RETURNS_SUMMARY.coolingOff, RETURNS_SUMMARY.changeOfMind, RETURNS_SUMMARY.howToReturn, RETURNS_SUMMARY.notReturnable].join(" "),
    returnPolicy: true,
  },
  {
    question: "What if a piece is faulty, wrong or damaged?",
    answer: "Contact us with your order number and leave the labels and packaging as they are. Your rights under the Consumer Protection Act apply. The return policy explains how faults, wrong pieces and missing parts are put right.",
    returnPolicy: true,
  },
  {
    question: "How do I contact you?",
    answer: `Call ${SHOWROOM.phones.map((phone) => phone.number).join(" or ")}, or email ${SHOWROOM.email}.`,
  },
];

function SelectedPieces({ products }: { products: StoreProduct[] }) {
  // ponytail: the first five pieces in Medusa's order; add a merchandised selection if the owner wants to choose.
  const pieces = products.slice(0, 5).map(listedPiece);
  if (!pieces.length) return null;
  return <section data-reveal id="selected-pieces" aria-labelledby="selected-pieces-title" className="mx-auto w-full max-w-7xl p-6">
    <div className="mb-6 flex items-end justify-between gap-4">
      <h2 id="selected-pieces-title" className="text-2xl font-bold tracking-tight md:text-3xl">Selected pieces</h2>
      <Link href="/shop" className="text-sm font-medium underline-offset-4 hover:underline">Shop all</Link>
    </div>
    <ul className="grid grid-cols-2 gap-x-2.5 gap-y-[22px] md:gap-x-5 md:gap-y-9 lg:grid-cols-4">
      {pieces.map((piece, index) => <ProductCard key={piece.id} piece={piece} featured={index === 0} eager={index === 0} />)}
    </ul>
  </section>;
}

function VisitShowroom() {
  return <section data-reveal id="visit" aria-labelledby="visit-title" className="mx-auto max-w-[1400px] px-4 py-16 md:px-6 md:py-24">
    <div className="grid gap-10 overflow-hidden rounded-xl border bg-primary p-8 text-primary-foreground md:grid-cols-2 md:p-12">
      <div className="space-y-4">
        <h2 id="visit-title" className="text-3xl font-bold tracking-tighter md:text-4xl">Visit the showroom</h2>
        <p className="md:text-lg">See the pieces in person at {SHOWROOM.name}. {SHOWROOM.note}</p>
      </div>
      <div className="grid gap-6 sm:grid-cols-2">
        <div className="flex items-start gap-3">
          <MapPin aria-hidden="true" className="mt-0.5 size-6 shrink-0" />
          <div>
            <h3 className="mb-1 font-medium">Address</h3>
            <address className="text-sm not-italic text-primary-foreground/80">{SHOWROOM.address}</address>
          </div>
        </div>
        <div className="flex items-start gap-3">
          <Clock aria-hidden="true" className="mt-0.5 size-6 shrink-0" />
          <div>
            <h3 className="mb-1 font-medium">Opening hours</h3>
            <table className="text-sm">
              <tbody>{SHOWROOM.hours.map((row) => <tr key={row.days}>
                <th scope="row" className="py-0.5 pr-6 text-left font-normal text-primary-foreground/80">{row.days}</th>
                <td className="py-0.5 font-medium whitespace-nowrap tabular-nums">{row.time}</td>
              </tr>)}</tbody>
            </table>
          </div>
        </div>
        <div className="flex items-start gap-3">
          <Phone aria-hidden="true" className="mt-0.5 size-6 shrink-0" />
          <div>
            <h3 className="mb-1 font-medium">Call us</h3>
            {SHOWROOM.phones.map((phone) => <p key={phone.number} className="text-sm"><span className="text-primary-foreground/80">{phone.label}: </span><span className="font-medium">{phone.number}</span></p>)}
          </div>
        </div>
        <div className="flex items-start gap-3">
          <Mail aria-hidden="true" className="mt-0.5 size-6 shrink-0" />
          <div>
            <h3 className="mb-1 font-medium">Email</h3>
            <p className="text-sm text-primary-foreground/80">For questions about a piece or an order.</p>
            <p className="mt-1 text-sm font-medium break-all">{SHOWROOM.email}</p>
          </div>
        </div>
      </div>
    </div>
  </section>;
}

export default async function HomePage() {
  const products = await listStoreProducts();
  const structuredData = homepageStructuredData();

  return <StorefrontMotion>
    {structuredData && <script type="application/ld+json" dangerouslySetInnerHTML={{ __html: structuredData }} />}
    <HomepageHero pieces={availableFeaturedPieces(products)} />

    <SelectedPieces products={products} />
    <CategoryTiles products={products} title="Shop by category" description="Every piece in the showroom, by room." />
    <VisitShowroom />

    <section data-reveal aria-labelledby="faq-title" className="mx-auto max-w-[1400px] px-4 py-24 md:px-6 lg:py-32">
      <div className="mx-auto mb-10 max-w-2xl text-center lg:mb-14">
        <h2 id="faq-title" className="text-2xl font-bold md:text-4xl md:leading-tight">Questions</h2>
        <p className="mt-1 text-muted-foreground">About the showroom, delivery and returns.</p>
      </div>
      <Accordion className="mx-auto max-w-2xl">
        {/* Triggers inherit their font (Mantine's unlayered button reset), so the item carries it. */}
        {faqs.map((faq) => <AccordionItem key={faq.question} value={faq.question} className="text-lg font-semibold">
          <AccordionTrigger>{faq.question}</AccordionTrigger>
          <AccordionContent className="text-base font-normal text-muted-foreground">
            {faq.answer}
            {faq.returnPolicy && <> <Link href="/policies/returns">Read the return policy</Link>.{!currentCustomerPolicies() && ` ${POLICY_DRAFT_NOTICE}`}</>}
          </AccordionContent>
        </AccordionItem>)}
      </Accordion>
    </section>
  </StorefrontMotion>;
}
