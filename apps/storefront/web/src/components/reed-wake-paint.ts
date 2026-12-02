type ReedPainter = (ctx: CanvasRenderingContext2D, width: number, height: number, elapsed: number) => void;

function between(lo: number, hi: number) {
  return lo + Math.random() * (hi - lo);
}

function reedStamp() {
  const tile = document.createElement("canvas");
  tile.width = 8;
  tile.height = 48;
  const ctx = tile.getContext("2d");
  if (!ctx) return tile;
  const flute = ctx.createLinearGradient(0, 0, 8, 0);
  flute.addColorStop(0, "rgba(255,244,207,.92)");
  flute.addColorStop(.33, "rgba(255,239,191,.98)");
  flute.addColorStop(.57, "rgba(245,214,158,.42)");
  flute.addColorStop(.77, "rgba(59,43,23,.55)");
  flute.addColorStop(1, "rgba(59,43,23,0)");
  ctx.fillStyle = flute;
  ctx.fillRect(0, 0, 8, 48);
  const taper = ctx.createLinearGradient(0, 0, 0, 48);
  taper.addColorStop(0, "transparent");
  taper.addColorStop(.32, "rgba(0,0,0,.65)");
  taper.addColorStop(.50, "black");
  taper.addColorStop(.72, "rgba(0,0,0,.55)");
  taper.addColorStop(1, "transparent");
  ctx.globalCompositeOperation = "destination-in";
  ctx.fillStyle = taper;
  ctx.fillRect(0, 0, 8, 48);
  return tile;
}

export function createReedWake(originX: number, originY: number): ReedPainter {
  const stamp = reedStamp();
  const phase = between(0, Math.PI * 2);
  const sign = originX < .5 ? 1 : -1;
  const speed = between(.33, .45);
  const slope = between(.35, .59);
  const pitch = 4.7; // Match the pitch of the fluted DK mask surface in reed-wake.module.css.
  const pulses = [0, -.30, between(.48, .64), between(1.0, 1.25), between(1.65, 1.95), between(2.2, 2.45)].map((delay, index) => ({
    delay, tail: between(.38, .53), drift: between(-.12, .12),
    sign: index % 3 === 1 ? -sign : sign,
    lane: index === 0 ? 0 : between(.13, .33) * (index % 2 ? 1 : -1),
    weight: index === 0 ? 1 : between(.78, .97),
  }));
  return (ctx, width, height, elapsed) => {
    if (width <= 0 || height <= 0) return;
    ctx.save();
    const alpha = ctx.globalAlpha;
    for (const pulse of pulses) {
      // Seed the first wake just behind the touch so its forks are already
      // visible when a tap lands over the open counter of the D.
      const age = (elapsed + .70 - pulse.delay + 4.2) % 4.2;
      const envelope = Math.min(1, age / .18, (4.2 - age) / .26);
      const tip = age * speed - .12;
      const tipY = originY * height + height * (pulse.lane + tip * pulse.drift + .07 * Math.sin(tip * 6 + phase));
      const start = originX + pulse.sign * (tip - pulse.tail);
      const end = originX + pulse.sign * tip;
      const min = Math.max(0, Math.min(start, end) * width);
      const max = Math.min(width, Math.max(start, end) * width + pitch);
      for (let x = Math.floor(min / pitch) * pitch; x < max; x += pitch) {
        const distance = (x / width - originX) * pulse.sign;
        const behind = tip - distance;
        if (behind < 0 || behind > pulse.tail || distance < -.16) continue;
        const tail = Math.max(0, 1 - behind / pulse.tail);
        const spacing = .75 + .25 * Math.sin(x / width * 38 + phase + pulse.delay * 4);
        const flicker = .65 + .35 * Math.cos(x / width * 15 - age * 3.6 + phase);
        const rise = Math.min(1, behind * 39 + .27);
        const length = height * (.11 + .30 * tail) * spacing;
        const fork = width * behind * slope;
        const across = Math.sin(behind * 13 + phase) * height * .028;
        const upper = tipY - fork * .73 + across;
        const lower = tipY + fork * 1.25 + across;
        const strength = Math.sqrt(tail) * rise * pulse.weight * spacing * envelope;
        ctx.globalAlpha = alpha * strength * .61;
        ctx.drawImage(stamp, x, upper - length * .96, pitch, length * 1.92);
        ctx.globalAlpha = alpha * strength;
        ctx.drawImage(stamp, x, upper - length * .5, pitch, length);
        ctx.globalAlpha *= flicker;
        ctx.drawImage(stamp, x, lower - length * .37, pitch, length * .74);
      }
    }
    ctx.restore();
  };
}
