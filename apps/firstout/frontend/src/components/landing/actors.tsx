import { createContext, useContext, useEffect, useRef, type ReactNode } from "react";
import { attach } from "./art/motion";
import type { Character } from "./art/cast";

export const MotionPaused = createContext(false);

export function Actor({
  name,
  right = true,
  delay = 0,
  className,
  id,
}: {
  name: Character;
  right?: boolean;
  delay?: number;
  className?: string;
  id?: string;
}) {
  const ref = useRef<HTMLSpanElement>(null);
  const paused = useContext(MotionPaused);
  const player = useRef<ReturnType<typeof attach> | null>(null);
  useEffect(() => {
    if (!ref.current) return;
    const p = attach(ref.current, name, { right, delay, reaction: true });
    player.current = p;
    return () => {
      p.destroy();
      player.current = null;
    };
  }, [name, right, delay]);
  useEffect(() => {
    player.current?.pause(paused);
  }, [paused, name, right, delay]);
  return <span aria-hidden="true" ref={ref} id={id} className={className} />;
}

export function Shelf({
  children,
  where,
  far = false,
}: {
  children: ReactNode;
  where: string;
  far?: boolean;
}) {
  return (
    <div data-place="" className={"landing " + where + (far ? " far" : "")}>
      <div className="perch" aria-hidden="true" />
      <div className="speech">
        <div className="words">{children}</div>
      </div>
    </div>
  );
}
