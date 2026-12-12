"use client";
import { Fragment, useState, useRef, useEffect } from "react";
import {
  ArrowRight,
  ArrowUpRight,
  ArrowUp,
  Chat,
  Menu,
  PauseFilled,
  PlayFilledAlt,
  ChevronRight,
  ShoppingBag,
  InventoryManagement,
  ShoppingCart,
  Wallet,
  UserMultiple,
  Locked,
  CheckmarkFilled,
  Add,
} from "@carbon/icons-react";
import {
  actors,
  answers,
  chapters,
  faqs,
  roleAdvice,
  team,
  shortLabels,
  type Samples,
  type Feature,
  type Chapter,
} from "./content";
import { explanation } from "./tips";
import { Sample, updateSample } from "./examples";
import { Brand, Headline } from "./illustrations";
import { Actor, Shelf, MotionPaused } from "./actors";
import { Workspace } from "./workspace";
import { startJourney } from "./journey";
import "./landing.css";
import "./examples.css";
import "./workspace.css";
import "./guide.css";

const topicIcons = { ShoppingBag, InventoryManagement, ShoppingCart, Wallet };
const defaults: Record<Chapter, Feature> = {
  buying: "catalogue",
  warehouse: "bins",
  selling: "till",
  books: "match",
};

function Signup() {
  return (
    <a className="button" href="https://app.firstout.co.za/sign-up">
      Get started <ArrowRight size={20} />
    </a>
  );
}

function Teams({
  role,
  change,
  following,
}: {
  role: number;
  change: (n: number) => void;
  following: boolean;
}) {
  return (
    <section id="teams" aria-label="Staff access">
      <div className="wrap spread">
        <div className="teamCopy">
          <span className="kicker">Team permissions</span>
          <h2>
            You decide who
            <br />
            can do what.
          </h2>
          <p>
            Give each person the access their job needs. Start with a standard role, then adjust it for the
            way your team shares buying, selling and accounts.
          </p>
          {!following && (
            <div className="helper">
              <Actor name="patch" id="patch" />
              <span>{roleAdvice[role]}</span>
            </div>
          )}
        </div>
        <div className="roleStack">
          <Shelf where="permissions" far>
            {roleAdvice[role]}
          </Shelf>
          <div className="teamDemo fo-app cds--g10">
            <div className="crumbs">
              <span>Administration</span> / Roles
            </div>
            <div className="prefs">
              <div className="topLine">
                <span className="contentIcon">
                  <UserMultiple size={20} />
                </span>
                <strong className="ty-heading03">Staff access</strong>
                <small>Example</small>
              </div>
              <div className="teamTabs" role="group" aria-label="Example roles">
                {team.map(([name], i) => (
                  <button key={name} onClick={() => change(i)} aria-pressed={i === role}>
                    {name}
                  </button>
                ))}
              </div>
              <div id="grants" aria-live="polite">
                {team[role][1].map((label, j) => (
                  <div key={label}>
                    <span>{label}</span>
                    {j === 3 ? (
                      <b>
                        <Locked />
                        Restricted
                      </b>
                    ) : (
                      <b className="yes">
                        <CheckmarkFilled />
                        Allowed
                      </b>
                    )}
                  </div>
                ))}
              </div>
            </div>
          </div>
        </div>
      </div>
    </section>
  );
}
function Questions({ visit }: { visit: (k: Feature) => void }) {
  const [active, select] = useState(-1);
  function detail(i: number) {
    if (i < 0) return "Thinking of switching? You can bring your product list and opening stock with you.";
    const [tip, key, cta] = answers[i];
    return (
      <>
        {tip}
        <button className="noteLink" onClick={() => visit(key)}>
          {cta} <ArrowRight />
        </button>
      </>
    );
  }
  return (
    <section className="faq" id="faq">
      <div className="wrap section">
        <div>
          <span className="kicker">FAQs</span>
          <h2>Common questions</h2>
          <Shelf where="answers">{detail(active)}</Shelf>
        </div>
        <div className="questions">
          {faqs.map(([question, answer], i) => (
            <details
              key={question}
              onToggle={(e) => {
                if (e.currentTarget.open) select(i);
                else select((current) => (current === i ? -1 : current));
              }}
            >
              <summary>
                {question}
                <Add size={22} />
              </summary>
              <p>{answer}</p>
              <Shelf where="related" far={i % 2 === 0}>
                {detail(i)}
              </Shelf>
            </details>
          ))}
        </div>
      </div>
    </section>
  );
}

export default function LandingPage() {
  const root = useRef<HTMLDivElement>(null);
  const menu = useRef<HTMLButtonElement>(null);
  const [mobile, showMenu] = useState(false);
  const [paused, pause] = useState(false);
  const [following, follow] = useState(true);
  const [stage, run] = useState(-1);
  const [role, changeRole] = useState(0);
  const [samples, update] = useState<Samples>({});
  const [active, select] = useState(defaults);
  useEffect(() => {
    if (mobile) root.current?.querySelector<HTMLAnchorElement>("#links a")?.focus();
  }, [mobile]);
  useEffect(() => {
    const node = root.current!;
    const stop = startJourney(node);
    const topics = node.querySelectorAll(".topics a"),
      sections = node.querySelectorAll(".chapter");
    let current = -1;
    function scroll() {
      let active = 0;
      sections.forEach((s, i) => {
        if (s.getBoundingClientRect().top < innerHeight * 0.32) active = i;
      });
      if (active === current) return;
      current = active;
      topics.forEach((a, i) =>
        i === active ? a.setAttribute("aria-current", "location") : a.removeAttribute("aria-current"),
      );
    }
    scroll();
    window.addEventListener("scroll", scroll, { passive: true });
    window.addEventListener("resize", scroll);
    return () => {
      stop();
      window.removeEventListener("scroll", scroll);
      window.removeEventListener("resize", scroll);
    };
  }, []);
  function reset() {
    update({});
    changeRole(0);
    select(defaults);
  }
  function visit(key: Feature, value?: number) {
    const id = chapters.find((c) => c[5].some((t) => t[0] === key))![0];
    if (value !== undefined) update((s) => updateSample(s, key, value));
    select((s) => ({ ...s, [id]: key }));
    run(-1);
    requestAnimationFrame(() => {
      root.current?.querySelector<HTMLElement>('[data-open="' + key + '"]')?.focus({ preventScroll: true });
      root.current?.querySelector("#" + id)?.scrollIntoView({ block: "start" });
    });
  }
  const motion = paused ? "Play animation" : "Pause animation";
  return (
    <MotionPaused.Provider value={paused}>
      <div
        className={"firstout-landing" + (following ? " following" : "") + (paused ? " quiet" : "")}
        id="top"
        ref={root}
        onKeyDown={(e) => {
          if (e.key === "Escape") {
            if (mobile) {
              showMenu(false);
              menu.current?.focus();
            } else if (stage >= 0) {
              run(-1);
              document.getElementById("start-tour")?.focus();
            }
          }
        }}
        onClick={(e) => {
          if (e.target instanceof Element) {
            if (!menu.current?.contains(e.target)) showMenu(false);
            if (e.target.closest('a[href^="#"]')) run(-1);
          }
        }}
      >
        <header className="mainNav">
          <div className="wrap">
            <Brand />
            <nav id="links" className={mobile ? "open" : ""}>
              <a href="#demo">Product</a>
              <a href="#features">Features</a>
              <a href="#teams">Teams</a>
              <a href="#faq">FAQ</a>
            </nav>
            <div className="account">
              <button
                id="followGuide"
                aria-label="Follow with the animated guide"
                aria-pressed={following}
                onClick={() => follow(!following)}
              >
                <Chat size={20} />
                <span>Guide</span>
              </button>
              <button id="motion" aria-label={motion} title={motion} onClick={() => pause(!paused)}>
                {paused ? <PlayFilledAlt size={20} /> : <PauseFilled size={20} />}
              </button>
              <a href="https://app.firstout.co.za/clerk-login" className="button small">
                Open Firstout <ArrowUpRight size={20} />
              </a>
              <button
                type="button"
                className="menu"
                aria-label="Navigation"
                aria-expanded={mobile}
                aria-controls="links"
                ref={menu}
                onClick={() => showMenu(!mobile)}
              >
                <Menu size={24} />
              </button>
            </div>
          </div>
        </header>
        <main>
          <section className="cloud">
            <div className="intro wrap">
              <Headline />
              <div className="actions">
                <Signup />
                <button className="button ghost" id="start-tour" onClick={() => run(0)}>
                  <PlayFilledAlt size={20} /> See how it works
                </button>
              </div>
              <button
                id="tag"
                className="figure left"
                data-label="Catalogue"
                aria-label="Explore catalogue"
                onClick={() => visit("catalogue")}
              />
              <button
                id="receipt"
                className="figure right"
                data-label="Till sales"
                aria-label="Explore till sales"
                onClick={() => visit("till")}
              />
              <button
                className="extra fern"
                data-label="Reorders"
                aria-label="Explore reorders"
                onClick={() => visit("reorder")}
              >
                <Actor name="fern" delay={2890} />
              </button>
              <button
                className="extra pip"
                data-label="Stock alerts"
                aria-label="Explore stock alerts"
                onClick={() => visit("reports", 0)}
              >
                <Actor name="pip" right={false} delay={95} />
              </button>
            </div>
            <Workspace
              visit={visit}
              stage={stage}
              run={run}
              transfer={samples.transfer ?? 0}
              reset={reset}
              following={following}
            />
          </section>
          <section id="features" aria-label="Explore Firstout features">
            <div className="sticky">
              <nav className="topics wrap" aria-label="Feature groups">
                {chapters.map(([id, short, title, icon]) => {
                  const Icon = topicIcons[icon];
                  return (
                    <a key={id} href={"#" + id}>
                      <Icon size={20} />
                      <span>{short}</span>
                      <b>{title}</b>
                    </a>
                  );
                })}
              </nav>
            </div>
            {chapters.map(([id, , name, , heading, list], i) => {
              const feature = active[id],
                [prompt, copy, more] = explanation(feature, samples);
              const far = id === "buying" || id === "selling";
              return (
                <section className="chapter" id={id} key={id} aria-labelledby={id + "Title"}>
                  <div className="spread wrap">
                    <div className="about">
                      <span className="kicker">
                        0{i + 1} &nbsp;/&nbsp; {name}
                      </span>
                      <h2 id={id + "Title"}>{heading}</h2>
                      <div className="subjects" role="group" aria-label={name + " examples"}>
                        {list.map(([key, title, description]) => (
                          <Fragment key={key}>
                            <button
                              type="button"
                              aria-controls={id + "Example"}
                              data-open={key}
                              aria-pressed={key === feature}
                              onClick={() => select((a) => ({ ...a, [id]: key }))}
                            >
                              <span>{title}</span>
                              <b>{shortLabels[key]}</b>
                              <ChevronRight size={20} />
                            </button>
                            {key === feature && <p className="aboutText">{description}</p>}
                          </Fragment>
                        ))}
                      </div>
                    </div>
                    <div id={id + "Example"} className="stageBox" role="group" aria-label={name + " demo"}>
                      <Shelf where="upper" far={far}>
                        <strong>{prompt}</strong>
                        {copy}
                      </Shelf>
                      <Sample
                        feature={feature}
                        samples={samples}
                        choose={(n) => update((s) => updateSample(s, feature, n))}
                        viewBins={() => visit("bins", 1)}
                      />
                      {!following && (
                        <div className="fieldNote">
                          <Actor className="coach" name={actors[id]} />
                          <div className="note" aria-live="polite">
                            <span>{copy}</span>
                          </div>
                        </div>
                      )}
                    </div>
                    <Shelf where="lower" far={!far}>
                      {more}
                    </Shelf>
                  </div>
                </section>
              );
            })}
          </section>
          <Teams role={role} change={changeRole} following={following} />
          <Questions visit={visit} />
          <Shelf where="finish" far>
            See how a delivery, a sale and a bank payment fit together in Firstout.
            <button className="noteLink" onClick={() => run(0)}>
              Take the tour <ArrowRight />
            </button>
          </Shelf>
          <section className="wrap end">
            <h2>Run your shop with Firstout.</h2>
            <Signup />
          </section>
        </main>
        <footer className="wrap">
          <Brand />
          <span>© Firstout 2026</span>
          <button className="motion" onClick={() => pause(!paused)}>
            {motion}
          </button>
          <a href="#top" className="back">
            Back to top <ArrowUp />
          </a>
        </footer>
        <svg aria-hidden="true" className="jumpLines" viewBox="0 0 96 48">
          <path
            d="M66 5H86 M26 23H80 M54 41H89"
            stroke="#161616"
            strokeWidth="3.3"
            strokeLinecap="round"
            fill="none"
          />
        </svg>
      </div>
    </MotionPaused.Provider>
  );
}
