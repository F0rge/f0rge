export function BrandCube() {
  return (
    <g>
      <path d="M.4 25.4L44 .2 87.6 25.4 44 51Z" fill="#76b6ff" />
      <path d="M44 50.3L87.6 25.4V75.8L44 101Z" fill="#0f62fe" />
      <path d="M.4 25.4L44 50.3V101L.4 75.8Z" fill="#092766" />
      <path d="M13 46.5L31.5 57.1V78.7L13 68Z" fill="white" />
      <path d="M50 68L67.5 57.9V49.1L83 53.6 67.5 76V67.2L50 77.3Z" fill="white" />
    </g>
  );
}

export function Brand() {
  return (
    <a href="#top" className="brand" aria-label="Firstout home">
      <svg
        xmlns="http://www.w3.org/2000/svg"
        width="447"
        height="102"
        viewBox="0 0 447 102"
        role="img"
        aria-label="Firstout"
      >
        <BrandCube />
        <g fill="#0c1730" fillRule="evenodd" transform="translate(107 11)">
          <path transform="translate(0 0)" d="M0 6H49V19H15V34H44V47H15V74H0Z" />
          <path transform="translate(54 0)" d="M0 23H14V74H0ZM0 5H14V17H0Z" />
          <path transform="translate(76 0)" d="M0 23H14V32Q18 22 32 22V36C20 35 14 40 14 49V74H0Z" />
          <path
            transform="translate(111 0)"
            d="M43 37H30C29 32 26 31 21 31C16 31 14 33 14 36C14 44 44 36 44 58C44 69 35 75 22 75C9 75 0 69 0 58H14C14 62 18 65 23 65C28 65 30 63 30 60C30 51 1 59 1 37C1 27 10 21.8 22 21.8Q41 22 43 37Z"
          />
          <path
            transform="translate(158 0)"
            d="M0 23H8V10H22V23H34V34H22V56Q22 63 29 63H34V74H24Q8 74 8 59V34H0Z"
          />
          <path
            transform="translate(195 0)"
            d="M0 48.5C0 32 10 21.8 26 21.8S52 32 52 48.5S42 75 26 75S0 65 0 48.5ZM14.6 48.5C14.6 58 18.5 63.5 26 63.5S37.4 58 37.4 48.5S33.5 33.3 26 33.3S14.6 39 14.6 48.5Z"
          />
          <path
            transform="translate(253 0)"
            d="M0 23H14V52Q14 63 23 63Q33 63 33 50V23H47V74H33V67Q28 75 17 75Q0 75 0 55Z"
          />
          <path
            transform="translate(305 0)"
            d="M0 23H8V10H22V23H34V34H22V56Q22 63 29 63H34V74H24Q8 74 8 59V34H0Z"
          />
        </g>
      </svg>
    </a>
  );
}
export function Headline() {
  return (
    <>
      <h1>
        <span>
          Stock and sales,
          <svg className="glints" viewBox="0 0 94 82" aria-hidden="true">
            <path d="M37 1Q38 33 67 34Q38 36 37 69Q35 36 5 34Q35 32 37 1ZM76 39Q77 57 93 58Q76 59 76 77Q75 59 59 58Q74 56 76 39Z" />
          </svg>
        </span>
        <br />
        in{" "}
        <span className="sync">
          sync.
          <svg viewBox="0 0 300 36" preserveAspectRatio="none" aria-hidden="true">
            <path
              fill="#0f62fe"
              d="M5 26 C40 12 213 -6 290 9 Q309 18 287 18 C191 15 105 27 9 35Q-5 36 5 26Z"
            />
          </svg>
        </span>
      </h1>
      <p>
        Firstout connects your till, warehouse and accounts. See what you can sell, what to order and who’s
        paid.
      </p>
      <svg className="spark" viewBox="0 0 54 62" aria-hidden="true">
        <path
          d="M26 3Q27 29 50 31Q27 33 26 59Q24 33 3 31Q25 29 26 3Z"
          fill="#78a9ff"
          stroke="#161616"
          strokeWidth="3"
          strokeLinejoin="round"
        />
      </svg>
      <svg className="small-spark" viewBox="0 0 54 62" aria-hidden="true">
        <path
          d="M26 3Q27 29 50 31Q27 33 26 59Q24 33 3 31Q25 29 26 3Z"
          fill="#0f62fe"
          stroke="#161616"
          strokeWidth="4"
          strokeLinejoin="round"
        />
      </svg>
      <svg
        className="doodle"
        viewBox="0 0 112 92"
        fill="none"
        stroke="#161616"
        strokeWidth="3.3"
        strokeLinecap="round"
        strokeLinejoin="round"
        aria-hidden="true"
      >
        <path d="M106 4C100 40 60 59 55 35C51 13 80 13 66 44C58 60 34 71 7 78M22 56L6 78L32 83" />
      </svg>
    </>
  );
}
export const chairColours = [
  ["#eee0ca", "#d4c2a8", "#a08d7b"],
  ["#aec9ae", "#83a785", "#537858"],
  ["#dd926d", "#bd6848", "#7d3a28"],
];
export function Chair({ i }: { i: number }) {
  const [a, b, c] = chairColours[i];
  return (
    <svg className="chair" aria-hidden="true" viewBox="0 0 170 128">
      <ellipse cx="84" cy="112" rx="74" ry="7" fill="#13294d" opacity=".08" />
      <path d="M37 84l-2 28h7l5-25m78 0 4 25h7l-2-29M114 81l2 17h6l1-17M23 77l2 19h6l2-19" fill="#452f27" />
      <path d="M25 67L23 30Q22 10 42 9L111 6Q134 3 133 25L130 75Z" fill={c} stroke={c} strokeWidth="2" />
      <path d="M34 70l-3-39Q29 15 46 12L114 9Q132 8 130 26L126 73Z" fill={a} />
      <path d="M36 61l-1-32Q34 17 47 16l66-3Q126 12 126 26l-3 40Z" fill={b} />
      <path d="M29 70l101-3 5 24-89 7-21-9Z" fill={c} />
      <path d="M46 63l70-3 19 14-93 7-14-10Z" fill={a} />
      <path d="M38 74l88-4q7 0 5 13l-91 7Z" fill={b} />
      <path d="M24 42q-10 3-10 14v23l23 18V58L24 45ZM131 40l14 10-19 42-16-10 3-28q0-14 18-14Z" fill={c} />
      <path d="M14 54q1-17 19-11l15 10-17 14ZM112 51q1-16 21-10l13 9-22 12Z" fill={a} />
      <path
        d="M30 90V65q0-14 13-13 13 0 13 14v31L39 98q-9 0-9-8ZM124 92V60q0-13 13-13t13 12v23q0 8-11 9Z"
        fill={b}
      />
      <path d="M32 89V65q1-11 10-11m84 32V60q0-10 10-10" fill="none" stroke={a} strokeWidth="1.8" />
      <path d="M55 91l67-5" stroke={c} strokeWidth="1.3" />
    </svg>
  );
}
