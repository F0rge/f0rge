import Link from "next/link";
import type { PolicyView } from "@/lib/customer-policies";
import { PublicEmailLink } from "./public-email-link";

function renderParagraph(text: string) {
  const parts = text.split(/(\[PLACEHOLDER:[^\]]+\]|[\w.+%-]+@[\w-]+(?:\.[\w-]+)+)/g);
  return parts.map((part, index) => {
    if (index % 2 === 0) return <span key={index}>{part}</span>;
    if (part.startsWith("[PLACEHOLDER:")) return <span key={index} className="bg-amber-100 px-0.5 text-foreground">{part}</span>;
    return <PublicEmailLink key={index} address={part} />;
  });
}

export function PolicyArticle({ page, section }: { page: PolicyView; section: string }) {
  return <article className="mx-auto w-full max-w-3xl px-4 py-10 break-words md:px-6 md:py-16">
    <h1 className="text-3xl font-bold tracking-tight md:text-4xl">{page.title}</h1>
    {page.blocks.map((block, index) => {
      if (block.type === "notice") return <p key={`${section}-notice-${index}`} className="mt-6 rounded-lg border p-4 text-sm" role="note">{block.text}</p>;
      if (block.type === "heading") return <h2 key={`${section}-heading-${index}`} id={block.id} className="mt-10 text-xl font-semibold">{block.text}</h2>;
      return <p key={`${section}-paragraph-${index}`} className="mt-4 leading-relaxed text-muted-foreground">{renderParagraph(block.text)}</p>;
    })}
    {page.links.length > 0 && <nav className="mt-10 flex flex-wrap gap-x-6 border-t pt-6" aria-label="Related policies">
      {page.links.map((link) => <Link key={link.href} href={link.href} className="inline-flex min-h-11 items-center text-sm font-medium underline underline-offset-4">{link.label}</Link>)}
    </nav>}
  </article>;
}
