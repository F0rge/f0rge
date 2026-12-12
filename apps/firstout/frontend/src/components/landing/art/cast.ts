/** Palette, model proportions, and movement period for the vector rigs. */
export type Member = {
  size: [number, number, number];
  palette: [string, string, string, string];
  cycle: number;
};
export const crew = {
  pip: {
    size: [143, 130, 114],
    palette: ["#ff633b", "#ffb08a", "#c73119", "#941a0b"],
    cycle: 3100,
  },
  hugo: {
    size: [198, 150, 129],
    palette: ["#8097b2", "#ccddec", "#425e7a", "#283f59"],
    cycle: 9600,
  },
  fern: {
    size: [142, 134, 119],
    palette: ["#74d7ad", "#ccf4d0", "#32a176", "#12634a"],
    cycle: 6900,
  },
  volt: {
    size: [124, 164, 103],
    palette: ["#ffee56", "#fffab9", "#c2a116", "#81621a"],
    cycle: 5400,
  },
  patch: {
    size: [170, 126, 102],
    palette: ["#27bdb5", "#98eddd", "#107871", "#07544c"],
    cycle: 7000,
  },
  nova: {
    size: [160, 160, 160],
    palette: ["#516c88", "#d7eaff", "#4e5867", "#172439"],
    cycle: 3000,
  },
} satisfies Record<string, Member>;
export type Character = keyof typeof crew;
