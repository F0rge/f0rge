import { media, sections } from "./sections";
import type { FlowId } from "./eligibility";

export type { FlowId } from "./eligibility";

type Study = {
  name: string;
  kind: "sofa" | "bed";
  media: string;
  sections: typeof sections;
  sheets: number;
  height: number;
  notice: string;
  finaleTitle: string;
  finaleBody: string;
  mobileScale: number;
};

// Keep chapter text and illustration coordinates in the dynamically imported player.
export const products: Record<FlowId, Study> = {
  delphine: {
    name: "Delphine", kind: "sofa", media, sections,
    sheets: 6, height: 1990, mobileScale: 1,
    notice: "Illustration of the design. Sections are shown separately for clarity.",
    finaleTitle: "Delphine", finaleBody: "",
  },
  scarlett: {
    name: "Scarlett", kind: "sofa", media: "/scarlett-flow",
    sheets: 5, height: 1920, mobileScale: 1,
    notice: "Milan 104 · Sections shown apart to illustrate the design.",
    finaleTitle: "Scarlett in full",
    finaleBody: "Across 450 cm, the angled seat meets the straight centre and the chaise reaches forward on the right.",
    sections: [
      {
        id: "0", name: "Angled seat", title: "A turn towards the room",
        copy: "The left seat turns inwards. A single broad cushion follows the angle, framed by a deeply channelled arm.",
        details: [
          { name: "Low base", x: 61.33, y: 83.87,
            copy: "The angled front edge continues beneath the seat, just above the dark feet." },
          { name: "Seat cushion", x: 56.22, y: 60.75,
            copy: "A fine raised seam follows the changing outline of the cushion." },
          { name: "Outer arm", x: 31.31, y: 44.19,
            copy: "Three rounded panels wrap the outside of the arm." },
          { name: "Back cushion", x: 63.93, y: 15.93,
            copy: "One horizontal line divides the wide cushion into two padded bands." },
        ],
      },
      {
        id: "1", name: "Centre seat", title: "Two backs, one seat",
        copy: "Two upright cushions sit above a single seat. The centre runs straight between the angled end and the chaise.",
        details: [
          { name: "Base", x: 33.06, y: 80.99,
            copy: "A shallow band of Milan 104 upholstery runs across the front." },
          { name: "Wide seat", x: 51.14, y: 57.14,
            copy: "An uninterrupted surface spans both back cushions." },
          { name: "Low back", x: 47.04, y: 39.2,
            copy: "The back sits below the cushion tops, leaving their upper edges visible." },
          { name: "Paired cushions", x: 62.41, y: 19.88,
            copy: "A slim gap separates the pair. Their stitched lines meet at the same height." },
        ],
      },
      {
        id: "2", name: "Chaise", title: "Room to stretch out",
        copy: "The right seat extends past the others. A long arm runs beside it, leaving the foot of the chaise open.",
        details: [
          { name: "Front edge", x: 35.43, y: 86.91,
            copy: "Two short dark feet lift the upholstered base just off the floor." },
          { name: "Long cushion", x: 44.16, y: 61.4,
            copy: "The same fine seam follows the cushion all the way around the extended end." },
          { name: "Long arm", x: 67.6, y: 39.3,
            copy: "The low arm follows the outer edge to the front of the chaise." },
          { name: "Scatter cushions", x: 53.53, y: 16.59,
            copy: "An olive square sits forward of a pale cushion against the arm." },
        ],
      },
    ],
  },
  kidman: {
    name: "Kidman", kind: "sofa", media: "/kidman-flow",
    sheets: 5, height: 1920, mobileScale: 1,
    notice: "Sand fabric · Solo 111 · Sections shown apart to illustrate the design.",
    finaleTitle: "The complete Kidman",
    finaleBody: "Two rows come together around the corner. The Kidman spans 450 cm across, shown here in Sand fabric.",
    sections: [
      {
        id: "0", name: "Left side", title: "Four soft curves",
        copy: "Follow the wide channels from the front of the seat to the top of the backrest.",
        details: [
          { name: "Seat", x: 78.07, y: 76.94,
            copy: "Four rounded panels carry the Sand fabric down to the low front edge." },
          { name: "Back", x: 68.28, y: 39.11,
            copy: "Each broad channel on the seat lines up with a curve on the back." },
          { name: "Arm", x: 18.14, y: 65.39,
            copy: "The low arm rolls over the outer edge and curves underneath." },
          { name: "Round cushions", x: 56.18, y: 14.78,
            copy: "A grey cushion sits between two lighter ones at the end of the sofa." },
        ],
      },
      {
        id: "1", name: "Corner", title: "Where the seats turn",
        copy: "A curved seat fills the angle between the two sides. The backrest fans out behind it.",
        details: [
          { name: "Corner seat", x: 54.84, y: 72.71,
            copy: "The seat widens towards the back and narrows at the inside bend." },
          { name: "Curved back", x: 56.36, y: 38.26,
            copy: "The upholstered channels turn with the seat, continuing around both sides." },
          { name: "Cushion pair", x: 53.04, y: 15.4,
            copy: "The grey and Sand cushions sit side by side in the curve." },
        ],
      },
      {
        id: "2", name: "Right side", title: "A rounded finish",
        copy: "At the far end, the outer arm sits below the backrest, leaving the round cushions in view.",
        details: [
          { name: "Front edge", x: 34.84, y: 79.99,
            copy: "The fabric curves over the seat and down the front in one continuous line." },
          { name: "Backrest", x: 49.51, y: 39.25,
            copy: "The outermost channel dips slightly as it meets the arm." },
          { name: "Side profile", x: 81.35, y: 59.87,
            copy: "A fine seam follows the top of the rounded arm." },
          { name: "Fabric detail", x: 43.93, y: 15.56,
            copy: "The circular cushions pick up the soft texture of the Sand upholstery." },
        ],
      },
    ],
  },
  simone: {
    name: "Simone", kind: "bed", media: "/simone-flow",
    sheets: 5, height: 1920, mobileScale: 1.3,
    notice: "Graphite Grey · Illustrative sections. Bedding and cushions shown for styling.",
    finaleTitle: "Simone in Graphite Grey",
    finaleBody: "The headboard extends beyond both sides of the bed. The low footboard leaves the stepped stitching in view.",
    sections: [
      {
        id: "0", name: "Headboard", title: "A fan of stitched lines",
        copy: "Four seams fan out from the centre. On each side, three more turn towards the edge of the wide headboard.",
        details: [
          { name: "Left steps", x: 17.65, y: 36.39,
            copy: "Rounded turns carry the stitching out beyond the side of the bed." },
          { name: "Central fan", x: 45.58, y: 36.93,
            copy: "The narrowest part of the fan sits just behind the pillows." },
          { name: "Right steps", x: 81.62, y: 52.29,
            copy: "Three horizontal lines mirror the pattern on the other side." },
        ],
      },
      {
        id: "1", name: "Surround", title: "Nine padded channels",
        copy: "Smooth side rails meet a low footboard. Nine upright panels run across its face in Graphite Grey fabric.",
        details: [
          { name: "Feet", x: 60.49, y: 74.81,
            copy: "Dark feet sit back from the upholstered edge, leaving a slim shadow beneath it." },
          { name: "Side rails", x: 82.32, y: 45.72,
            copy: "A clean line of upholstery runs the length of each side." },
          { name: "Footboard", x: 34.7, y: 67.02,
            copy: "Narrow seams divide the softly rounded front into nine channels." },
        ],
      },
      {
        id: "2", name: "Styling", title: "Layers of linen",
        copy: "The low throw leaves the channelled front in view. Bedding and cushions are shown for styling only.",
        details: [
          { name: "Bed linen", x: 64.7, y: 79.8,
            copy: "White bed linen gives the grey upholstery a crisp outline." },
          { name: "Throw", x: 60.29, y: 48.98,
            copy: "A folded throw follows the curve of the bed and drapes over the sides." },
          { name: "Pillows", x: 47.94, y: 12.6,
            copy: "Low pillows leave the headboard’s central stitching visible." },
          { name: "Scatter cushions", x: 43.03, y: 32.03,
            copy: "Dark piping outlines the taller pair behind two smaller textured cushions." },
        ],
      },
    ],
  },
};
