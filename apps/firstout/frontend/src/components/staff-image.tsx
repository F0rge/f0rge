"use client";

import { useCallback, type ImgHTMLAttributes } from "react";
import { queryOptions, useQuery } from "@tanstack/react-query";
import { ApiError } from "@/lib/api";
import { staffFetch } from "@/lib/staff-fetch";

type ImageProps = Omit<ImgHTMLAttributes<HTMLImageElement>, "src">;

export function staffImageQuery(src: string) {
  return queryOptions({
    queryKey: ["staff-image", src],
    queryFn: async ({ signal }) => {
      const response = await staffFetch(src, { signal });
      if (!response.ok) {
        throw new ApiError(response.status, "Image unavailable", response.headers.get("Retry-After"));
      }
      return {
        blob: await response.blob(),
        immutable: response.headers.get("Cache-Control")?.split(",").some(
          (directive) => directive.trim() === "immutable",
        ),
      };
    },
    staleTime: (query) => query.state.data?.immutable ? Infinity : 0,
    // The photo service signals temporary pressure with 503 and Retry-After: 1.
    // Query's default backoff waits 1, 2, 4, 8 and 16 seconds, covering a slow upload.
    retry: (count, error) => count < 5 && error instanceof ApiError && error.status === 503 && error.detail === "1",
  });
}

function ProtectedImage({ src, alt, ...props }: ImageProps & { src: string }) {
  const image = useQuery(staffImageQuery(src));
  const revalidating = !image.data?.immutable && image.fetchStatus !== "idle";
  const blob = image.isError || revalidating ? undefined : image.data?.blob;
  const attach = useCallback((element: HTMLImageElement | null) => {
    if (!element || !blob) return;
    const url = URL.createObjectURL(blob);
    element.src = url;
    return () => URL.revokeObjectURL(url);
  }, [blob]);

  if (!blob) return null;
  // Authenticated blob URLs cannot use the Next image optimizer.
  // eslint-disable-next-line @next/next/no-img-element
  return <img {...props} ref={attach} alt={alt ?? ""} />;
}

export function StaffImage({ src, ...props }: ImageProps & { src?: string }) {
  return src ? <ProtectedImage src={src} {...props} /> : null;
}
