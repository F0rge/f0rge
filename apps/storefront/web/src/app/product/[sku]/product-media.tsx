"use client";

import { Button, Tabs, TabsContent, TabsList, TabsTrigger } from "@f0rge/ui";
import { Box, Expand, Images, Layers, Ruler } from "lucide-react";
import dynamic from "next/dynamic";
import { useEffect, useRef, useState, type ReactNode } from "react";
import { productFlow } from "@/components/delphine/eligibility";
import { PieceImage } from "@/components/piece-image";
import { productFilm } from "@/components/product-films";
import { designFor } from "@/components/room/studies/designs";
import type { Study } from "@/components/room/studies/products";
import type { Room } from "@/components/room/room-data";
import { RoomDialog } from "@/components/room/room-dialog";
import { RoomGallery } from "@/components/room/room-gallery";
import type { MedusaVariant, StoreProduct } from "@/lib/medusa";
import { publishedDimensions } from "@/lib/product-dimensions";
import { selectedImages } from "@/lib/product-variants";
import { DimensionsFit } from "./dimensions-fit";
import styles from "./product-media.module.css";

const ProductFlow = dynamic(() => import("@/components/delphine/flow").then((module) => module.DelphineFlow), {
  loading: () => <p role="status" className="py-12 text-center">Opening exploded view…</p>,
});

type Props = {
  product: StoreProduct;
  variant?: MedusaVariant;
  room?: Room;
  study?: Study;
  price: string;
  purchase: ReactNode;
  selectPhoto: (index: number) => void;
};

// Keyed by selected variant. Media choices are local to a finish, while the
// purchase controls belong to the product and stay mounted across tab changes.
export function ProductMedia({ product, variant, room, study, price, purchase, selectPhoto }: Props) {
  const images = selectedImages(product, variant).filter((url) => url.trim());
  const film = productFilm(variant?.sku, images);
  const entry = images.length && variant ? room?.entries[variant.id] : undefined;
  const hasTour = !!(entry || study);
  const flow = images.length ? productFlow(variant?.sku) : undefined;
  const measurements = publishedDimensions(product, variant);
  const components = variant?.metadata?.component_dimensions_cm;
  const tabs = [
    { id: "gallery", label: "Gallery", icon: Images, available: images.length > 0 },
    { id: "room", label: "3D tour", icon: Box, available: hasTour },
    { id: "inside", label: "Exploded view", icon: Layers, available: !!flow },
    { id: "dimensions", label: "Dimensions", icon: Ruler, available: !!(measurements.length || components?.length) },
  ].filter((tab) => tab.available);
  const [selected, setActive] = useState<string>();
  const active = selected ?? tabs[0]?.id;
  const [photo, setPhoto] = useState(0);
  const [expanded, setExpanded] = useState(false);
  const launcher = useRef<HTMLButtonElement>(null);
  const list = useRef<HTMLDivElement>(null);

  function expandRoom(button: HTMLButtonElement) {
    launcher.current = button;
    window.history.pushState({ room: variant?.id }, "", "#lounge");
    setExpanded(true);
  }

  useEffect(() => {
    if (!hasTour) return;
    function restore(event: PopStateEvent) {
      const open = event.state?.room === variant?.id && location.hash === "#lounge";
      setExpanded(open);
      if (expanded && !open) requestAnimationFrame(() => launcher.current?.focus({ preventScroll: true }));
    }
    window.addEventListener("popstate", restore);
    return () => window.removeEventListener("popstate", restore);
  }, [hasTour, expanded, variant?.id]);

  function backToProduct() {
    setActive(tabs[0]?.id);
    const target = document.getElementById("product-title");
    target?.focus({ preventScroll: true });
    target?.scrollIntoView({ block: "start", behavior: "instant" });
  }

  if (!tabs.length) return <div data-main-image className="mt-5 h-48 overflow-hidden rounded-xl sm:h-72">
    <PieceImage product={{ title: product.title }} />
    <p className="sr-only">No photo yet for {product.title}</p>
  </div>;

  const dialog = { expanded, onClose: () => expanded ? setExpanded(false) : backToProduct() };
  const lounge = study && variant ? <RoomDialog {...dialog} study={study} sku={variant.sku} /> :
    entry && room && <RoomDialog {...dialog} entry={entry} listings={room.listings} />;

  function panel(id: string) {
    switch (id) {
      case "gallery":
        return <RoomGallery title={product.title} variantTitle={variant?.title} film={film} images={images}
          active={active === id && !expanded} index={photo} select={(index) => { setPhoto(index); selectPhoto(index); }} />;
      case "room":
        return <>
          <div className="mb-2 flex items-center justify-between gap-2">
            <p className="text-sm text-muted-foreground">{study?.design.name ?? "The Delphine Lounge"}</p>
            <Button type="button" className="h-11" variant="outline" aria-haspopup="dialog"
              onClick={(event) => expandRoom(event.currentTarget)}><Expand aria-hidden /> Full view</Button>
          </div>
          {lounge}
        </>;
      case "inside":
        return flow && <ProductFlow flowId={flow.id} title={product.title} price={price} purchase={purchase}
          onBack={backToProduct} onRoom={hasTour ? expandRoom : undefined} />;
      case "dimensions":
        return <DimensionsFit title={product.title} sku={variant?.sku} gallery={images}
          measurements={measurements} components={components} />;
    }
  }

  return <div className={styles.media}>
    {/* Retain the mounted gallery when a room arrives after the product. */}
    {tabs.length === 1 && !designFor(variant?.sku) ? panel(tabs[0].id) :
      <Tabs value={active} onValueChange={(id) => {
        if (typeof id !== "string") return;
        setActive(id);
        if (id === "room" || (id === "dimensions" && window.matchMedia("(max-width: 900px)").matches)) {
          list.current?.scrollIntoView({ block: "start", behavior: "instant" });
        }
      }} className={styles.tabs}>
        <TabsList hidden={tabs.length < 2} ref={list} variant="line" aria-label={`Explore ${product.title}`} className={styles.list}>
          {tabs.map(({ id, label, icon: Icon }) => <TabsTrigger key={id} value={id}>
            <Icon aria-hidden />{label}
          </TabsTrigger>)}
        </TabsList>
        {tabs.map(({ id }) => <TabsContent key={id} value={id} keepMounted={id === "gallery"} className="min-w-0 text-base">
          {panel(id)}
        </TabsContent>)}
      </Tabs>}
    {expanded && active !== "room" && lounge}
  </div>;
}
