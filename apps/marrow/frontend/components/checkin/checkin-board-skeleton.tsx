export function CheckinBoardSkeleton() {
  return (
    <div className="journal-layout animate-pulse" role="status" aria-busy="true">
      <span className="sr-only">Loading check-in</span>
      <div className="h-[300px] rounded-[26px] bg-muted min-[761px]:h-[65vh]" />
      <div className="space-y-8 pt-5">
        <div className="h-10 w-1/2 rounded-xl bg-muted" />
        {[100, 50, 50].map((height, i) => (
          <div key={i} style={{ height }} className="rounded-xl bg-muted" />
        ))}
      </div>
    </div>
  )
}
