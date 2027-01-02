/**
 * One turn in the agent conversation.
 *
 * A user turn is a right-aligned bubble, because it is a short thing the
 * operator said and the shape is what makes a thread readable at a glance. An
 * assistant turn renders inline with no bubble: the answer is the page rather
 * than a card sitting on it, and wrapping a three-hundred-line strategy in a
 * chat bubble makes it look like an attachment instead of the artifact it is.
 *
 * Security, and neither of these is optional
 * ------------------------------------------
 *
 * The model is untrusted input. It reads tool output, symbol names and broker
 * rejection text, any of which can carry someone else's instructions, so what
 * it emits is rendered and never interpreted:
 *
 * - **`skipHtml`, and no `rehype-raw`.** Raw HTML is never parsed into
 *   elements, so there is no allowlist to get subtly wrong. `rehype-sanitize`
 *   is deliberately absent too: nothing is being sanitised because nothing is
 *   being parsed.
 * - **`img: () => null`.** Markdown images are blocked outright, not just raw
 *   `<img>` tags. An image URL is an exfiltration channel: a model steered by
 *   injected content embeds a secret in a URL and the browser fetches it to
 *   the attacker's host without anybody clicking anything. This module feeds
 *   tool output back into the context, so it is exposed to exactly that. The
 *   images and videos a connector made are shown by `MediaItems` instead, from
 *   this server only, and never from an address in the model's text.
 *
 * Streaming, and why the fence matters
 * ------------------------------------
 *
 * A code artifact is not re-highlighted per token. While its fence is still
 * open the block renders as plain monospace text, and CodeMirror mounts only
 * once the block closes. Highlighting a half-written file on every token is
 * wasted work and it visibly flickers, so the message is split at the start of
 * the unterminated fence: everything before it is finished markdown, and the
 * tail is the artifact still being written.
 *
 * Visualizations, and why they are not simply appended
 * ----------------------------------------------------
 *
 * A turn can draw more than once, and the answer usually reads as "here is the
 * chart, and here is what it says". Each entry of `message.viz` records how
 * much prose had been written when it arrived, so the prose is cut at those
 * offsets and the blocks go back where the model drew them. Stacking every
 * chart after the answer would put the third one's commentary above it.
 *
 * The cut is taken inside the finished markdown only. An anchor past the start
 * of an open fence is clamped to it, so a chart that landed while a code block
 * was still being written appears just before that block rather than splitting
 * it in half and leaving markdown to parse two unterminated fences.
 */

import { ChevronRight } from 'lucide-react'
import { type ComponentProps, Fragment, memo, useCallback, useMemo, useState } from 'react'
import Markdown, { type Components, type ExtraProps } from 'react-markdown'
import remarkGfm from 'remark-gfm'
import { Button } from '@/components/ui/button'
import { Collapsible, CollapsibleContent, CollapsibleTrigger } from '@/components/ui/collapsible'
import { failedActions } from '@/lib/agent/failedActions'
import { type BotLook, BUILTIN_LOOK } from '@/lib/agent/mascot/look'
import { turnMedia } from '@/lib/agent/media'
import type { AgentMessage } from '@/lib/agent/useAgentStream'
import { userBubbleStyle } from '@/lib/agent/userBubble'
import { ViewHostContext } from '@/lib/agent/viewHost'
import type { AgentVizItem } from '@/lib/agent/viz'
import { cn } from '@/lib/utils'
import {
  AnswerCell,
  AnswerHeaderCell,
  AnswerLinks,
  AnswerTable,
  AnswerTableBody,
  AnswerTableHead,
  AnswerTableRow,
} from './AnswerTable'
import { lacksDetails, placesOrders, WaitingCalls } from './ApprovalParts'
import { AttachmentChip } from './AttachmentChip'
import { CodeArtifact } from './CodeArtifact'
import { CompactionDivider } from './CompactionNote'
import { MediaItems } from './MediaItems'
import { MessageActions } from './MessageActions'
import { MessageEditor } from './MessageEditor'
import { ExactTimeLine, useExactTime } from './MessageTime'
import { OpeningLine } from './OpeningLine'
import { QuestionCard } from './QuestionCard'
import { ReportCaption } from './ReportCaption'
import { McpAppCards, ToolTimeline } from './ToolTimeline'
import { TurnStatusLine } from './TurnStatusLine'
import { UsageBadge } from './UsageBadge'
import { VizBlock } from './viz/VizBlock'

// ---------------------------------------------------------------------------
// Markdown
// ---------------------------------------------------------------------------

function CodeRenderer({ className, children }: ComponentProps<'code'> & ExtraProps) {
  const text = String(children ?? '')
  const language = /language-([\w+#-]+)/.exec(className ?? '')?.[1] ?? null
  // react-markdown routes fenced blocks and inline spans through the same
  // component. A fence carries a language class, or, with no info string, at
  // least one newline; an inline span has neither.
  const isBlock = language !== null || text.includes('\n')

  if (!isBlock) {
    return (
      <code className="rounded bg-muted px-1 py-0.5 font-mono text-[0.85em] text-foreground">
        {children}
      </code>
    )
  }
  return <CodeArtifact code={text.replace(/\n$/, '')} language={language} />
}

const MARKDOWN_COMPONENTS: Components = {
  // See the module docstring. Blocking markdown images, not only raw <img>,
  // is what closes the exfiltration channel; do not soften this to a filter.
  img: () => null,
  // The artifact is a block element and cannot legally live inside a <pre>,
  // so the <pre> is unwrapped and the code component renders the whole thing.
  pre: ({ children }) => <>{children}</>,
  code: CodeRenderer,
  a: ({ children, href }) => (
    <a
      href={href}
      target="_blank"
      rel="noreferrer noopener"
      className="text-primary underline underline-offset-2 hover:no-underline"
    >
      {children}
    </a>
  ),
  table: AnswerTable,
  thead: AnswerTableHead,
  tbody: AnswerTableBody,
  tr: AnswerTableRow,
  th: AnswerHeaderCell,
  td: AnswerCell,
}

const PROSE_CLASSES = cn(
  'text-sm leading-relaxed text-foreground break-words',
  '[&>*:first-child]:mt-0 [&>*:last-child]:mb-0',
  '[&_p]:my-3',
  '[&_ul]:my-3 [&_ul]:list-disc [&_ul]:pl-5',
  '[&_ol]:my-3 [&_ol]:list-decimal [&_ol]:pl-5',
  '[&_li]:my-1',
  '[&_h1]:mt-5 [&_h1]:mb-2 [&_h1]:text-base [&_h1]:font-semibold',
  '[&_h2]:mt-5 [&_h2]:mb-2 [&_h2]:text-base [&_h2]:font-semibold',
  '[&_h3]:mt-4 [&_h3]:mb-2 [&_h3]:text-sm [&_h3]:font-semibold',
  '[&_h4]:mt-4 [&_h4]:mb-2 [&_h4]:text-sm [&_h4]:font-semibold',
  '[&_strong]:font-semibold [&_em]:italic',
  '[&_blockquote]:my-3 [&_blockquote]:border-l-2 [&_blockquote]:border-border [&_blockquote]:pl-3 [&_blockquote]:text-muted-foreground',
  '[&_hr]:my-4 [&_hr]:border-border'
)

/**
 * Markdown prose, memoized on the text so a re-render that changed nothing else
 * does not re-parse the answer.
 */
const Prose = memo(function Prose({ text }: { text: string }) {
  if (!text) return null
  return (
    <div className={PROSE_CLASSES}>
      <AnswerLinks text={text}>
        <Markdown remarkPlugins={[remarkGfm]} skipHtml components={MARKDOWN_COMPONENTS}>
          {text}
        </Markdown>
      </AnswerLinks>
    </div>
  )
})

// ---------------------------------------------------------------------------
// Splitting a streaming answer at its open fence
// ---------------------------------------------------------------------------

interface FenceSplit {
  /** Everything up to the unterminated fence. Complete markdown. */
  closed: string
  /** The open fence's info string, or null when there is no open fence. */
  openLanguage: string | null
  /** The code written so far inside the open fence. */
  openCode: string
  hasOpenFence: boolean
}

const FENCE_LINE = /^ {0,3}(`{3,}|~{3,})(.*)$/

/**
 * Split a message at the start of a fence that has not closed yet.
 *
 * This is what keeps a streaming artifact out of the markdown parser until it
 * is finished. The prefix is stable, complete markdown that parses to the same
 * tree on every flush; the tail is the block still being written.
 *
 * @param text - The accumulated assistant prose.
 * @returns The finished prefix, and the open block if there is one.
 */
export function splitAtOpenFence(text: string): FenceSplit {
  const lines = text.split('\n')
  let fenceStart = -1
  let marker = ''

  for (let index = 0; index < lines.length; index += 1) {
    const match = FENCE_LINE.exec(lines[index])
    if (!match) continue
    if (fenceStart < 0) {
      fenceStart = index
      marker = match[1]
      continue
    }
    // A closer uses the same character, is at least as long, and names no
    // language. Anything else inside a fence is content, including a fence
    // drawn with the other character.
    const closes =
      match[1][0] === marker[0] && match[1].length >= marker.length && match[2].trim() === ''
    if (closes) {
      fenceStart = -1
      marker = ''
    }
  }

  if (fenceStart < 0) {
    return { closed: text, openLanguage: null, openCode: '', hasOpenFence: false }
  }

  const info = FENCE_LINE.exec(lines[fenceStart])?.[2] ?? ''
  const language = info.trim().split(/\s+/)[0] || null
  return {
    closed: lines.slice(0, fenceStart).join('\n'),
    openLanguage: language,
    openCode: lines.slice(fenceStart + 1).join('\n'),
    hasOpenFence: true,
  }
}

// ---------------------------------------------------------------------------
// Interleaving the visualizations with the prose
// ---------------------------------------------------------------------------

/** Where the finished prose is cut, and what goes there; null is a bare cut. */
interface TurnBlock {
  key: string
  at: number
  viz: AgentVizItem | null
}

/** One prose run and the visualization that follows it, if any. */
interface TurnPart extends Omit<TurnBlock, 'at'> {
  /** Finished markdown. Empty when two blocks arrived with nothing between. */
  text: string
}

/**
 * The blocks with a bare cut wherever a tool step began inside the prose, so
 * what the bot said before a step and after it stand as two messages.
 */
function withStepCuts(blocks: TurnBlock[], steps: readonly number[], length: number): TurnBlock[] {
  const inside = [...new Set(steps)].filter((at) => at > 0 && at < length)
  if (inside.length === 0) return blocks
  const cuts = inside.map((at) => ({ key: `step-${at}`, at, viz: null }))
  return [...blocks, ...cuts].sort((a, b) => a.at - b.at)
}

/**
 * Cut the finished prose at each visualization's anchor and at each tool step.
 *
 * The anchors are non-decreasing because prose only grows, but they are read
 * off the wire, so each one is clamped forward to the previous cut and back to
 * the end of the finished markdown. That keeps the parts in order whatever the
 * offsets say, and keeps every cut outside an open code fence.
 *
 * @param prose - The finished markdown, before any unterminated fence.
 * @param viz - The turn's visualizations, in arrival order.
 * @param steps - Where each tool step began in the prose.
 * @returns The parts, in render order. Each prose run keeps a stable key, so
 *   a flush that appended one token re-parses the tail and nothing else.
 */
export function splitTurn(
  prose: string,
  viz: readonly AgentVizItem[],
  steps: readonly number[] = []
): TurnPart[] {
  const drawn = viz.map((item, index) => ({ key: `viz-${index}`, at: item.at, viz: item }))
  const blocks = withStepCuts(drawn, steps, prose.length)
  if (blocks.length === 0) {
    return prose ? [{ key: 'prose-0', text: prose, viz: null }] : []
  }

  const parts: TurnPart[] = []
  let cursor = 0
  for (const block of blocks) {
    const at = Math.min(Math.max(block.at, cursor), prose.length)
    parts.push({ key: block.key, text: prose.slice(cursor, at), viz: block.viz })
    cursor = at
  }

  const tail = prose.slice(cursor)
  if (tail) parts.push({ key: 'prose-tail', text: tail, viz: null })
  return parts
}

// ---------------------------------------------------------------------------
// Turn parts
// ---------------------------------------------------------------------------

function Reasoning({ text }: { text: string }) {
  const [open, setOpen] = useState(false)
  if (!text) return null

  return (
    <Collapsible
      open={open}
      onOpenChange={setOpen}
      className="rounded-lg border border-border bg-muted/30"
    >
      <CollapsibleTrigger className="flex w-full items-center gap-2 rounded-lg px-2.5 py-1.5 text-left text-xs text-muted-foreground transition-colors hover:bg-muted/60">
        <ChevronRight
          className={cn('h-3.5 w-3.5 shrink-0 transition-transform', open && 'rotate-90')}
          aria-hidden
        />
        Reasoning
      </CollapsibleTrigger>
      <CollapsibleContent>
        <p className="border-t border-border px-3 py-2 text-xs leading-relaxed whitespace-pre-wrap break-words text-muted-foreground">
          {text}
        </p>
      </CollapsibleContent>
    </Collapsible>
  )
}

const NOTICE_CLASSES: Record<string, string> = {
  info: 'border-border bg-muted/40 text-muted-foreground',
  warning:
    'border-amber-500/60 bg-amber-50 text-amber-900 dark:border-amber-600/60 dark:bg-amber-950/40 dark:text-amber-200',
  error:
    'border-red-500/60 bg-red-50 text-red-900 dark:border-red-600/60 dark:bg-red-950/40 dark:text-red-200',
}

function Notices({ notices }: { notices: AgentMessage['notices'] }) {
  if (notices.length === 0) return null
  return (
    <div className="space-y-1.5">
      {notices.map((notice, index) => (
        // react-doctor-disable-next-line react-doctor/no-array-index-as-key -- notices are only ever appended (useAgentStream adds to the end), so a position never changes item, and the paragraph holds no state
        <p
          key={`${notice.level}-${index}-${notice.message.slice(0, 24)}`}
          className={cn(
            'rounded-md border px-2.5 py-1.5 text-xs leading-relaxed',
            NOTICE_CLASSES[notice.level] ?? NOTICE_CLASSES.info
          )}
        >
          {notice.message}
        </p>
      ))}
    </div>
  )
}

/**
 * The approval prompt for a run that paused on a mutating tool call.
 *
 * The stream ends on a confirm frame with no done frame, so without this the
 * run is parked with nothing able to release it. Approving here is only a
 * decision: the risk guard still runs inside the tool body afterwards, reads no
 * prompt, and can still refuse.
 */
function PendingConfirm({
  pending,
  onConfirm,
  busy,
  sandboxBot,
}: {
  pending: NonNullable<AgentMessage['pending']>
  onConfirm: (decisions: Record<string, boolean>) => void
  busy: boolean
  sandboxBot: boolean
}) {
  const decide = useCallback(
    (approved: boolean) => {
      const decisions: Record<string, boolean> = {}
      for (const requirement of pending.requirements) {
        decisions[requirement.id || requirement.tool_call_id] = approved
      }
      onConfirm(decisions)
    },
    [onConfirm, pending.requirements]
  )

  const incomplete = lacksDetails(pending.requirements)

  // The run was bound to the sandbox, or its bot was moved there since: the
  // server sends the order there either way.
  const toSandbox = pending.paper || sandboxBot

  return (
    <div className="space-y-2 rounded-lg border border-amber-500/60 bg-amber-50 p-3 dark:border-amber-600/60 dark:bg-amber-950/40">
      <p className="text-xs font-medium text-amber-900 dark:text-amber-200">
        This turn is waiting for your approval.
      </p>
      {toSandbox && placesOrders(pending.requirements) && (
        <p className="text-xs text-amber-900 dark:text-amber-200">
          This bot trades in the sandbox. What you approve goes there, not to your broker.
        </p>
      )}
      <WaitingCalls calls={pending.requirements} runId={pending.runId} toSandbox={toSandbox} />
      {pending.level ? (
        <p className="text-xs text-muted-foreground" data-approval-level>
          Approval level: {pending.level}
        </p>
      ) : null}
      {/* Desktop: the card arrives on the stream's confirm frame, a moment
          before the turn stops running, and `confirm` ignores a decision
          while a turn runs. Both buttons wait for it, so a click is never
          dropped with nothing to show for it. */}
      <div className="flex gap-2">
        <Button type="button" size="sm" onClick={() => decide(true)} disabled={incomplete || busy}>
          Approve
        </Button>
        <Button
          type="button"
          size="sm"
          variant="outline"
          onClick={() => decide(false)}
          disabled={busy}
        >
          Reject
        </Button>
      </div>
    </div>
  )
}

// ---------------------------------------------------------------------------
// The message
// ---------------------------------------------------------------------------

export interface MessageProps {
  message: AgentMessage
  /** Resume a paused run. Omitted where the surface cannot approve anything. */
  onConfirm?: (decisions: Record<string, boolean>) => void
  /**
   * Replace this question and discard everything after it. Omitted where the
   * surface cannot edit, and while a turn is streaming.
   */
  onEdit?: (messageId: string, text: string) => void
  /** Ask the last question again. Offered on a turn that failed. */
  onRetry?: () => void
  /**
   * Answer this turn's questions with the trader's next message. Offered only
   * on the newest message, so a card nothing has been said after.
   */
  onAnswer?: (text: string) => void
  /** Undo this fresh start. Offered only while no message follows it. */
  onUndoFreshStart?: (dividerId: string) => void
  /** True while any turn is streaming. Editing mid-run would race the answer. */
  busy?: boolean
  /** Whether the turn's tokens and cost show under it: the `show_usage` agent setting. */
  showUsage?: boolean
  /**
   * Whether the turn's tool steps and reasoning show: the `show_tool_calls`
   * agent setting. Off, the turn shows its live status line and its answer;
   * approvals, questions, charts, errors and failed actions show either way.
   */
  showToolCalls?: boolean
  /** Whether the trader's own message wears the bot's colour: `color_user_bubbles`. */
  colorBubble?: boolean
  /** The chat's bot trades in the sandbox, so an order waiting here goes there. */
  sandboxBot?: boolean
  /** The chat the turn is in, for a card that reads again. Null until it is saved. */
  conversationId?: number | null
  /** What the chat's bot looks like, for the line under a running answer. */
  look?: BotLook
  className?: string
}

/**
 * Render one turn.
 *
 * @param message - The turn, live or rehydrated from a stored conversation.
 */
export const Message = memo(function Message({
  message,
  onConfirm,
  onEdit,
  onRetry,
  onAnswer,
  onUndoFreshStart,
  busy = false,
  showUsage = false,
  showToolCalls = true,
  colorBubble = false,
  sandboxBot = false,
  conversationId = null,
  look = BUILTIN_LOOK,
  className,
}: MessageProps) {
  const [editing, setEditing] = useState(false)
  const time = useExactTime(message.at)
  const split = useMemo(
    () => (message.role === 'assistant' ? splitAtOpenFence(message.content) : null),
    [message.role, message.content]
  )
  const steps = useMemo(
    () => message.tools.flatMap((tool) => (typeof tool.at === 'number' ? [tool.at] : [])),
    [message.tools]
  )
  const parts = useMemo(
    () => splitTurn(split?.closed ?? '', message.viz, steps),
    [split?.closed, message.viz, steps]
  )
  const media = useMemo(() => turnMedia(message.tools), [message.tools])
  const host = useMemo(() => ({ conversationId }), [conversationId])
  const failed = useMemo(
    () => failedActions(message.tools, message.streaming),
    [message.tools, message.streaming]
  )

  if (message.compaction) {
    return (
      <CompactionDivider
        id={message.id}
        summary={message.compaction.summary}
        by={message.compaction.by}
        onUndo={onUndoFreshStart}
        className={className}
      />
    )
  }

  if (message.role === 'user' && message.origin) {
    return (
      <OpeningLine
        id={message.id}
        origin={message.origin}
        content={message.content}
        time={time}
        className={className}
      />
    )
  }

  if (message.role === 'user') {
    if (editing && onEdit) {
      // Full width while editing. The bubble is right-aligned and capped at
      // 85%, which is right for reading and cramped for writing.
      return (
        <div className={cn('flex justify-end', className)} data-message-id={message.id}>
          <MessageEditor
            value={message.content}
            onCancel={() => setEditing(false)}
            onSend={(text) => {
              setEditing(false)
              onEdit(message.id, text)
            }}
            className="w-full"
          />
        </div>
      )
    }

    return (
      <div
        className={cn('group flex flex-col items-end gap-1', className)}
        data-message-id={message.id}
        {...time.props}
      >
        {/* Above the bubble, because a file is context for the question rather
            than part of it. There is no image to show: the server records what
            a file was and never its bytes. */}
        {message.attachments.length > 0 && (
          <div className="flex max-w-[85%] flex-wrap justify-end gap-1.5">
            {message.attachments.map((item) => (
              <AttachmentChip
                key={`${item.name}-${item.size}`}
                name={item.name}
                kind={item.kind}
                size={item.size}
              />
            ))}
          </div>
        )}
        <div
          className={cn(
            'max-w-[85%] rounded-2xl rounded-br-md px-4 py-2.5 text-sm leading-relaxed whitespace-pre-wrap break-words',
            !colorBubble && 'bg-primary text-primary-foreground'
          )}
          style={colorBubble ? userBubbleStyle(look.color) : undefined}
          data-testid="user-bubble"
        >
          {message.content}
          {message.sentMidTurn && (
            <div
              className={cn(
                'mt-1 text-xs leading-4',
                colorBubble ? 'opacity-90' : 'text-primary-foreground/75'
              )}
            >
              sent mid-turn
            </div>
          )}
        </div>
        <ExactTimeLine text={time.shown} />
        <MessageActions
          text={message.content}
          onEdit={onEdit ? () => setEditing(true) : undefined}
          disabled={busy}
        />
      </div>
    )
  }

  return (
    <div className={cn('group space-y-3', className)} data-message-id={message.id} {...time.props}>
      <ReportCaption report={message.report} />
      {showToolCalls && message.reasoning && <Reasoning text={message.reasoning} />}
      <ViewHostContext.Provider value={host}>
        {showToolCalls && message.tools.length > 0 && (
          <ToolTimeline
            tools={message.tools}
            live={message.streaming}
            textLength={message.content.length}
          />
        )}
        {!showToolCalls && (
          <McpAppCards
            tools={message.tools}
            live={message.streaming}
            textLength={message.content.length}
          />
        )}
      </ViewHostContext.Provider>
      {/* Fragments, not wrappers: the turn's `space-y-3` spaces DOM children,
          so a div per part would move every gap one level down. */}
      {parts.map((part) => (
        <Fragment key={part.key}>
          {part.text ? <Prose text={part.text} /> : null}
          {part.viz ? (
            <VizBlock
              item={part.viz}
              streaming={message.streaming}
              conversationId={conversationId}
            />
          ) : null}
        </Fragment>
      ))}
      {split?.hasOpenFence && (
        <CodeArtifact code={split.openCode} language={split.openLanguage} streaming />
      )}
      {/* Desktop: also when the steps show, where a refused order says only
          that it failed until it is opened. */}
      <MediaItems items={media} />
      {failed.map((item) => (
        <p
          key={item.id}
          className={cn(
            'rounded-md border px-2.5 py-1.5 text-xs leading-relaxed',
            NOTICE_CLASSES.error
          )}
          data-testid="failed-action"
        >
          {item.text}
        </p>
      ))}
      {message.streaming && <TurnStatusLine answerId={message.id} look={look} />}
      <Notices notices={message.notices} />
      {message.questions.map((set) => (
        <QuestionCard key={set.id} set={set} onAnswer={onAnswer} />
      ))}
      {message.pending && onConfirm && (
        <PendingConfirm
          pending={message.pending}
          onConfirm={onConfirm}
          busy={busy}
          sandboxBot={sandboxBot}
        />
      )}
      {message.quickModel && (
        <p className="text-xs text-muted-foreground" data-testid="quick-model-note">
          Answered by the quick model, {message.quickModel}
        </p>
      )}
      {showUsage && message.usage && <UsageBadge usage={message.usage} />}
      {/* Actions last, so they sit under the answer rather than over it. Not
          offered mid-stream: copying half an answer is rarely what was meant. */}
      {!message.streaming && (
        <MessageActions text={message.content} onRetry={onRetry} disabled={busy} />
      )}
      <ExactTimeLine text={time.shown} />
    </div>
  )
})
