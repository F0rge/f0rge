import { Bookmark, BookmarkCheck } from 'lucide-react'
import { Button, FetchError } from '@f0rge/ui'
import { handleMutationError } from '@f0rge/ui/api'
import { useCreateHypothesis, useHypotheses } from '@/lib/api/hooks'
import { followQuestion } from '@/lib/signals/questions'
import type { Outcome, Factor } from '@/lib/signals/patterns'
import Link from 'next/link'
import { toast } from 'sonner'

export function FollowQuestion({ outcome, factor, size }: { outcome: Outcome; factor: Factor; size: number }) {
  const questions = useHypotheses()
  const create = useCreateHypothesis()
  if (questions.isError)
    return <FetchError message="Couldn’t load saved questions." onRetry={() => void questions.refetch()} />
  const { existing, data } = followQuestion(outcome, factor, size, questions.data || [])
  async function follow() {
    try {
      await create.mutateAsync(data)
      toast.success('Question saved')
    } catch (error) {
      handleMutationError(error, 'Couldn’t save this question.')
      void questions.refetch()
    }
  }
  if (create.isSuccess && !questions.isFetching && !existing)
    return (
      <Link className="primary" href="/hypotheses">
        <BookmarkCheck size={16} />
        View saved questions
      </Link>
    )
  if (existing)
    return (
      <Link className="primary" href={'/hypotheses#question-' + existing.id}>
        <BookmarkCheck size={16} />
        View saved question
      </Link>
    )
  return (
    <Button
      className="primary"
      disabled={questions.isPending || create.isPending || create.isSuccess}
      onClick={follow}
    >
      <Bookmark size={16} />
      {create.isPending || create.isSuccess ? 'Saving…' : 'Follow this question'}
    </Button>
  )
}
