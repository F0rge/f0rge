import type { Metadata } from "next";
import type { ReactNode } from "react";
import Link from "next/link";
import { Clock, Mail, MapPin, Phone } from "lucide-react";
import { Accordion, AccordionContent, AccordionItem, AccordionTrigger } from "@f0rge/ui";
import { StorefrontMotion } from "@/components/storefront-motion";
import { CategoryTiles } from "@/components/category-tiles";
import { CloserLook } from "@/components/closer-look";
import { HomepageHero, type FeaturedPiece } from "@/components/homepage-hero";
import { PublicEmailLink } from "@/components/public-email-link";
import { COLLECTION_ADDRESS, DELIVERY_DESCRIPTION } from "@/lib/checkout-fulfillment";
import { homepageStructuredData } from "@/lib/homepage-structured-data";
import { listStoreProducts, productPath, type MedusaVariant, type StoreProduct } from "@/lib/medusa";
import { selectedImages } from "@/lib/product-variants";
import { POLICY_DRAFT_NOTICE, RETURNS_SUMMARY, currentCustomerPolicies } from "@/lib/customer-policies";
import { SHOWROOM } from "@/lib/showroom";
import { variantHref } from "@/lib/shop-filters";
import { publicPageMetadata } from "@/lib/storefront-metadata";

export const dynamic = "force-dynamic";

const roomPhotoDirectory = "https://medusa.firstout.co.za/static/homepage-rooms-2026-11";
const featuredPieces = [
  {
    sku: "P62698PC2",
    name: "Hamilton Dining Table",
    photo: "hamilton",
    alt: "Hamilton’s pale dining top and gold-coloured bases in the courtyard dining room",
    position: "57% 51%",
  },
  {
    sku: "P62668X2",
    name: "Maya Dining Chair",
    photo: "maya",
    alt: "The curved Maya Dining Chair seen from above beside a round stone-topped dining table",
    position: "70% 54%",
  },
  {
    sku: "P62683PC2",
    name: "Parks Console Table",
    photo: "parks",
    alt: "The Parks Console Table with its pale top and dark octagonal base against a tiled entry wall",
    position: "45% 54%",
  },
  {
    sku: "P62727PC4",
    name: "Davis Coffee Table Set",
    photo: "davis",
    alt: "Two overlapping grey marble Davis coffee tables with black supports in a furnished living room",
    position: "53% 59%",
  },
  {
    sku: "P62686PC4",
    name: "Simone King Bed – Antique Gold",
    photo: "simone",
    alt: "The Antique Gold Simone King Bed in a sunlit bedroom",
    position: "50% 56%",
  },
  {
    sku: "P62663",
    name: "Zoe Dining Chair",
    photo: "zoe",
    alt: "A pale upholstered Zoe Dining Chair in the foreground at the courtyard dining table",
    position: "35% 54%",
  },
];

export const metadata: Metadata = publicPageMetadata({
  title: "DasKasas | Sofas, Dining Tables & Bedroom Furniture",
  absoluteTitle: true,
  description: "Shop sofas, armchairs, dining tables, beds and coffee tables online at DasKasas.",
  path: "/",
  image: {
    url: `${roomPhotoDirectory}/${featuredPieces[0].photo}-room.webp`,
    alt: featuredPieces[0].alt,
    width: 1536,
    height: 1024,
  },
});

function availableFeaturedPieces(products: StoreProduct[]): FeaturedPiece[] {
  const catalogue = new Map<string, { product: StoreProduct; variant: MedusaVariant }>();
  for (const product of products) {
    for (const variant of product.variants) {
      if (variant.sku) catalogue.set(variant.sku, { product, variant });
    }
  }

  return featuredPieces.flatMap(({ sku, name, photo, alt, position }) => {
    const match = catalogue.get(sku);
    if (!match) return [];
    const { product, variant } = match;
    const href = productPath(product);
    return [{
      sku,
      name,
      href: product.variants.length === 1 ? href : variantHref(href, variant.id),
      room: { src: `${roomPhotoDirectory}/${photo}-room.webp`, alt, position },
      studio: {
        src: selectedImages(product, variant)[0] || `/merchandising/homepage/${photo}-studio.webp`,
        alt: `${name} in the studio`,
      },
    }];
  });
}

const faqs: { question: string; answer: ReactNode; returnPolicy?: true }[] = [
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
    answer: <>Call {SHOWROOM.phones.map((phone) => phone.number).join(" or ")}, or email <PublicEmailLink address={SHOWROOM.email} />.</>,
  },
];

function VisitShowroom() {
  return <section data-reveal id="visit" aria-labelledby="visit-title" className="mx-auto max-w-[1400px] px-4 py-16 md:px-6 md:py-24">
    <div className="grid gap-10 overflow-hidden rounded-xl border bg-primary p-8 text-primary-foreground md:grid-cols-2 md:p-12" data-glass-dark>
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
            <p className="mt-1 text-sm font-medium"><PublicEmailLink address={SHOWROOM.email} /></p>
          </div>
        </div>
      </div>
    </div>
  </section>;
}

export default async function HomePage() {
  const products = await listStoreProducts();
  const pieces = availableFeaturedPieces(products);
  const structuredData = homepageStructuredData();

  return <StorefrontMotion>
    {structuredData && <script type="application/ld+json" dangerouslySetInnerHTML={{ __html: structuredData }} />}
    <HomepageHero pieces={pieces} />
    <CloserLook pieces={pieces} />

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
