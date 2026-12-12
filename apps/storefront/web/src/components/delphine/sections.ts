export const media = "/delphine-flow";

export const sections = [
  {
    id: "chaise",
    name: "Chaise",
    title: "The chaise",
    copy: "The wide end seat faces into the room. Open shelves run along the front, just below the wood-tone ledge.",
    details: [
      { name: "Bolster", x: 62.3, y: 14.5,
        copy: "A slim roll sits behind the angled back cushion. The leather curves around its ends." },
      { name: "Channel stitching", x: 41.8, y: 54.4,
        copy: "Parallel seams cross the chaise and turn down over the front edge of the seat." },
      { name: "Open shelves", x: 26.1, y: 70.7,
        copy: "A low ledge doubles as a shelf. Two narrow dividers leave space underneath for books." },
    ],
  },
  {
    id: "long-seat",
    name: "Long seat",
    title: "The long seat",
    copy: "Two broad cushions line the longer side. At the end, a small open shelf sits just outside the arm.",
    details: [
      { name: "Back cushions", x: 44.1, y: 18.0,
        copy: "Two cushions sit along the low back. A smaller square cushion leans against the arm." },
      { name: "Grey leather", x: 59.1, y: 55.4,
        copy: "Seams divide the seat into narrow bands. The grey upholstery includes split leather." },
      { name: "Side shelf", x: 23.4, y: 65.5,
        copy: "There’s room for a book on the little shelf beside the arm. Its opening faces the room." },
    ],
  },
  {
    id: "corner",
    name: "Corner",
    title: "The corner",
    copy: "The long seat turns into the back row here. Three cushions soften the right angle above a smooth seat.",
    details: [
      { name: "Corner cushion", x: 49.0, y: 20.7,
        copy: "A square cushion tucks into the space between the two larger back cushions." },
      { name: "Upholstered backs", x: 60.4, y: 40.3,
        copy: "Two low panels meet at a right angle behind the cushions." },
      { name: "Smooth seat", x: 44.8, y: 62.1,
        copy: "The corner seat has a smooth top. The stitching picks up again on the adjoining seats." },
    ],
  },
  {
    id: "centre-seat",
    name: "Centre seat",
    title: "The centre seat",
    copy: "One broad cushion sits above the stitched seat. The back ends here, leaving the next seat open on both sides.",
    details: [
      { name: "Back cushion", x: 48.6, y: 16.3,
        copy: "A single wide cushion follows the full width of this seat." },
      { name: "Low back", x: 41.2, y: 41.7,
        copy: "The low panel behind the cushion ends beside the open seat." },
      { name: "Stitched seat", x: 54.3, y: 62.5,
        copy: "Parallel channels run towards the front of the seat and continue over its edge." },
    ],
  },
  {
    id: "open-seat",
    name: "Open seat",
    title: "The open seat",
    copy: "A low seat without arms or a back breaks up the row. The inset table sits directly beside it.",
    details: [
      { name: "Seat cushion", x: 49.5, y: 22.7,
        copy: "An uninterrupted stretch of grey leather covers the seat from front to back." },
      { name: "Low base", x: 48.7, y: 67.4,
        copy: "A slim upholstered platform follows the outline of the seat. Short feet lift it clear of the floor." },
    ],
  },
  {
    id: "table",
    name: "Table",
    title: "The inset table",
    copy: "Two wood-tone surfaces sit between the open seat and the chaise. One leaves a recess for small items.",
    details: [
      { name: "Short ledge", x: 26.2, y: 22.0,
        copy: "The short ledge leaves part of the recess open, so a book can sit below seat height." },
      { name: "Tabletop", x: 64.6, y: 31.4,
        copy: "The wider surface reaches the outside edge of the chaise and leaves space for a tray." },
      { name: "Recess", x: 43.1, y: 50.9,
        copy: "The open well sits below the narrow ledge, beside the wider tabletop." },
    ],
  },
];

export const chapters = [...sections.map((section) => section.name), "Finale"];

// One viewport per stop. Leave a small plateau around each exploded view so
// a shopper can stop scrolling and select a detail without pixel-perfect aim.
export function chapterAt(position: number) {
  const offset = Math.max(0, Math.min(sections.length, position));
  const index = Math.round(offset);
  const t = Math.max(0, Math.min(1, (Math.abs(offset - index) - 0.1) / 0.38));
  return { index, joined: t * t * (3 - 2 * t) };
}
