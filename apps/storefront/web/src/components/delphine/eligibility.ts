// The illustration is finish-specific. Keep other variants on their existing product pages.
const studies = [
  { sku: "P20254PC6", id: "delphine", name: "Delphine" },
  { sku: "P20301PC3", id: "scarlett", name: "Scarlett" },
  { sku: "P20307PC3", id: "kidman", name: "Kidman" },
  { sku: "P62687PC4", id: "simone", name: "Simone" },
] as const;

export type FlowId = (typeof studies)[number]["id"];

export function productFlow(sku: string | null | undefined) {
  return studies.find((study) => study.sku === sku);
}
