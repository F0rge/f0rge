// Static markup only. Storefront data is assigned using DOM properties after load.
export const roomDocument = `<!doctype html>
<html lang="en-ZA">
  <head>
    <meta charset="utf-8" />
    <meta name="viewport" content="width=device-width, initial-scale=1, viewport-fit=cover" />
    <title>The Delphine lounge · DasKasas</title>
    <link rel="icon" href="data:," />
    <link rel="stylesheet" href="/room/room.css" />
  </head>
  <body>
    <div id="loading" role="status">Preparing the Delphine lounge…</div>
    <main id="stage">
      <canvas
        tabindex="0"
        aria-label="Interactive lounge. Drag to orbit, scroll or pinch to zoom. Use W A S D to orbit, plus or minus to zoom and zero to reset."
      ></canvas>
      <div id="shade"></div>
      <header>
        <div class="brand"><img alt="" src="/brand/dk-champagne.png" /><span>DasKasas</span></div>
        <h1>The Delphine lounge</h1>
      </header>
      <div id="utilities">
        <button
          class="pill"
          data-icon="gallery"
          id="gallery"
          aria-label="Render gallery"
          title="Render gallery"
          hidden
        >
          <span>Gallery</span>
        </button>
        <div class="pill" aria-label="Lighting" role="group">
          <button data-icon="sun" id="day" aria-label="Daylight" title="Daylight" aria-pressed="true">
            <span>Daylight</span>
          </button>
          <button data-icon="moon" id="evening" aria-label="Evening" title="Evening" aria-pressed="false">
            <span>Evening</span>
          </button>
        </div>
        <button
          class="pill"
          id="guide"
          data-icon="help"
          aria-label="How to explore"
          title="How to explore"
        ></button>
      </div>
      <div id="pins">
        <button data-id="delphine" aria-label="Explore Delphine Sofa"><span>Delphine Sofa</span></button>
        <button data-id="kinita" aria-label="Explore Kinita Coffee Table">
          <span>Kinita Coffee Table</span>
        </button>
        <button data-id="biles" aria-label="Explore Biles Swivel Chair">
          <span>Biles Swivel Chair</span>
        </button>
      </div>
      <div id="measures" hidden>
        <span class="measure" id="sofaSize">Sofa ≈ 4.70 m</span>
        <span class="measure" id="tableSize">1.20 m</span>
        <span class="measure" id="seatSize">0.88 m</span>
        <p>Illustrative layout · Approximate dimensions</p>
      </div>
      <p id="hint">Drag to orbit · Scroll to zoom<br />Choose a + to see the piece</p>
      <nav class="pill" aria-label="Explore the setting">
        <button data-view="room" data-icon="room" aria-pressed="true">Room</button>
        <button data-view="plan" data-icon="plan" aria-pressed="false">Floor plan</button>
        <button data-view="pieces" data-icon="pieces" aria-pressed="false">Pieces <small>3</small></button>
      </nav>
      <div id="tools" class="pill">
        <button
          id="markers"
          data-icon="marker"
          aria-label="Hide product pins"
          title="Hide product pins"
        ></button>
        <button id="out" data-icon="minus" aria-label="Zoom out" title="Zoom out"></button>
        <button id="in" data-icon="plus" aria-label="Zoom in" title="Zoom in"></button>
        <button id="home" data-icon="reset" aria-label="Reset camera" title="Reset camera"></button>
      </div>
    </main>
    <aside id="detail" aria-label="Product details" hidden>
      <div class="sidehead">
        <button id="prev" data-icon="left" aria-label="Previous piece"></button>
        <span id="counter"></span>
        <button id="next" data-icon="right" aria-label="Next piece"></button>
        <button data-icon="close" id="close" aria-label="Close product details"></button>
      </div>
      <div class="study">
        <figure>
          <button id="enlarge" aria-label="Enlarge photograph">
            <img id="photo" alt="" /><i data-icon="expand"></i>
          </button>
          <figcaption class="tabs">
            <button data-photo="1">Setting</button>
            <button data-photo="0">Studio</button>
            <button data-photo="2">Detail</button>
            <button data-photo="3">Finish</button>
          </figcaption>
        </figure>
        <section>
          <h2 tabindex="-1" id="name"></h2>
          <p id="finish"></p>
          <dl>
            <div>
              <dt>Width</dt>
              <dd></dd>
            </div>
            <div>
              <dt>Depth</dt>
              <dd></dd>
            </div>
            <div>
              <dt>Height</dt>
              <dd></dd>
            </div>
          </dl>
          <p id="note"></p>
          <a id="product"><span></span><strong></strong><i data-icon="link"></i></a>
        </section>
      </div>
    </aside>
    <dialog id="help">
      <button class="dismiss" data-icon="close" aria-label="Close guide"></button>
      <h2>Explore the lounge</h2>
      <p>Fine detail adds richer textures and live reflections. Switch it off for smoother movement on slower devices.</p>
      <p>
        Drag to look around. Scroll or pinch to move closer. Select a piece or its + to compare the 3D model
        with the original photographs. The two detail tabs bring the 3D camera closer to the same feature.
      </p>
      <p>
        Floor plan shows the arrangement from above. Drag to pan and use the reset arrow to return to the
        starting view.
      </p>
      <p>
        Use W A S D to move, + and − to zoom, and 0 to reset. Left and right change views or cycle through the
        pieces. Escape closes a detail.
      </p>
      <p>
        These are visual models. The chair and coffee table use published dimensions. The sofa size, finishes
        and room are estimates. Check measurements before ordering.
      </p>
    </dialog>
    <dialog id="lightbox">
      <button class="dismiss" data-icon="close" aria-label="Close photograph"></button>
      <img alt="" />
    </dialog>
    <dialog id="stills" aria-label="Daylight render gallery">
      <button class="dismiss" data-icon="close" aria-label="Close gallery"></button>
      <img alt="" />
      <div class="caption">
        <button id="backShot" data-icon="left" aria-label="Previous render"></button>
        <div aria-live="polite">
          <div id="shotIndex"></div>
          <div id="shotTitle"></div>
        </div>
        <button id="nextShot" data-icon="right" aria-label="Next render"></button>
        <button id="visitShot" data-icon="room">Explore in 3D</button>
      </div>
    </dialog>
    <div id="fallback" hidden>
      <h1>The Delphine lounge</h1>
      <p>
        3D is unavailable on this device. Browse the daylight renders or choose a piece below.
      </p>
      <button id="fallbackGallery" data-icon="gallery" hidden>Browse daylight renders</button>
    </div>
    <div id="status" role="status" class="sr"></div>
  </body>
</html>
`;
