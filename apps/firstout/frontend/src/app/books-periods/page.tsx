import { redirect } from "next/navigation";
import { legacyBooksUrl } from "@/lib/books-period";

export default async function LegacyPage({
  searchParams,
}: {
  searchParams: Promise<Record<string, string | string[] | undefined>>;
}) {
  const params = new URLSearchParams();
  for (const [key, values] of Object.entries(await searchParams)) {
    if (values !== undefined) for (const value of [values].flat()) params.append(key, value);
  }
  redirect(legacyBooksUrl("/books-periods", params)!);
}
