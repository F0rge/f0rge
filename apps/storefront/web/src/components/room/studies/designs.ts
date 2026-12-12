// A room is defined once, by the SKU and finish actually modelled. Its second
// SKU gets the very same scene with the camera focused on that piece.
export const designs = [
  // Dining
  { sku: "P35043PC2", companion: "P61625", name: "Glass House", type: "dining", scheme: "linen", wall: "glazing", seats: 6 },
  { sku: "P35067", companion: null, name: "Chrome Studio", type: "dining", scheme: "slate", wall: "arch", seats: 0 },
  { sku: "P61399", companion: "P62663", name: "Saturn Dining Room", type: "dining", scheme: "clay", wall: "oak", seats: 4 },
  { sku: "P61601", companion: "P62666", name: "Chela Rotunda", type: "round", scheme: "moss", wall: "arch", seats: 4 },
  { sku: "P61602", companion: "P62131X2", name: "Chela Dining Room", type: "dining", scheme: "cocoa", wall: "panels", seats: 6 },
  { sku: "P62721PC2", companion: "P62696", name: "Cassia Gallery", type: "dining", scheme: "linen", wall: "oak", seats: 8 },
  { sku: "P62698PC2", companion: "P62668X2", name: "Hamilton Dining Room", type: "dining", scheme: "slate", wall: "panels", seats: 6 },
  { sku: "P62699PC3", companion: "P62662", name: "Hayden Terrace", type: "round", scheme: "clay", wall: "glazing", seats: 4 },
  // Bedrooms
  { sku: "P36410PC2", companion: "P36441", name: "Eva Suite", type: "bed", scheme: "moss", wall: "panels" },
  { sku: "P62687PC4", companion: "P62695", name: "Simone Suite", type: "bed", scheme: "linen", wall: "oak" },
  { sku: "P62686PC4", companion: "P62728", name: "Simone Garden Suite", type: "bed", scheme: "slate", wall: "arch" },
  // Living rooms
  { sku: "P20301PC3", companion: "P62726PC6", name: "Scarlett Lounge", type: "sofa", scheme: "cocoa", wall: "oak" },
  { sku: "P60867PC2", companion: "P61425", name: "Avanzi Loft", type: "sofa", scheme: "clay", wall: "panels" },
  { sku: "P20307PC3", companion: "P62727PC4", name: "Kidman Courtyard", type: "sofa", scheme: "moss", wall: "glazing" },
  { sku: "P20302PC3", companion: "P60857", name: "Kidman Loft", type: "sofa", scheme: "linen", wall: "arch" },
  { sku: "P20328", companion: "P61551PC2", name: "Kidman Salon", type: "sofa", scheme: "slate", wall: "oak" },
  { sku: "P20326", companion: "P62675PC2", name: "Kidman Drawing Room", type: "sofa", scheme: "linen", wall: "panels" },
  { sku: "P20327", companion: "P62676PC2", name: "Kidman Reading Room", type: "side", scheme: "clay", wall: "arch" },
  { sku: "P20329", companion: "P61350", name: "Kidman Sunroom", type: "sofa", scheme: "moss", wall: "glazing" },
  { sku: "P20331PC6", companion: "P62674", name: "Zendaya Lounge", type: "chair", scheme: "slate", wall: "panels" },
] as const;

export type Design = (typeof designs)[number];

export function designFor(sku: string | null | undefined) {
  return sku ? designs.find((design) => design.sku === sku || design.companion === sku) : undefined;
}
