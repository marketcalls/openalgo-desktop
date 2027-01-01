import type { McpConnectorTool, McpToolArgument, McpToolText } from '@/api/agentMcp'

const FACTS = ['enum', 'default', 'minimum', 'maximum', 'format'] as const

/** A value a service wrote, as text: a word as it is, anything else as JSON. */
function asText(value: unknown): string {
  return typeof value === 'string' ? value : JSON.stringify(value)
}

/** An argument's type and limits in one line, such as `string, required, enum: ["a","b"]`. */
function facts(argument: McpToolArgument, required: boolean): string {
  const stated = FACTS.filter((fact) => argument[fact] !== undefined).map(
    (fact) => `${fact}: ${JSON.stringify(argument[fact])}`
  )
  const kind = argument.type === undefined ? 'any' : asText(argument.type)
  return [kind, required ? 'required' : 'optional', ...stated].join(', ')
}

/** One tool's description and arguments, word for word as the agent is given them. */
function ToldText({ told }: { told: McpToolText }) {
  const args = Object.entries(told.input_schema?.properties ?? {})
  const required = told.input_schema?.required ?? []
  const unnamed = required.filter((name) => !args.some(([known]) => known === name))
  return (
    <div className="mt-1 max-h-72 space-y-2 overflow-auto rounded-md border border-line bg-muted/40 p-2">
      <p className="whitespace-pre-wrap wrap-anywhere">
        {told.description || 'It has no description.'}
      </p>
      {args.length > 0 ? (
        <dl className="space-y-1">
          {args.map(([name, argument]) => (
            <div key={name}>
              <dt className="wrap-anywhere">
                <span className="font-mono text-foreground">{name}</span>{' '}
                {facts(argument, required.includes(name))}
              </dt>
              {argument.description ? (
                <dd className="pl-3 whitespace-pre-wrap wrap-anywhere">{argument.description}</dd>
              ) : null}
            </div>
          ))}
        </dl>
      ) : null}
      {unnamed.length > 0 ? (
        <p className="wrap-anywhere">
          It also requires, without describing it: {unnamed.join(', ')}
        </p>
      ) : null}
      {args.length + unnamed.length === 0 ? <p>It takes no arguments.</p> : null}
      {told.cut ? (
        <p className="text-warning">
          A text here is longer than the agent is given, so it ends early for both of you.
        </p>
      ) : null}
    </div>
  )
}

/** Which parts of a tool read otherwise than when the trader allowed it. */
function changedParts(was: McpToolText, now: McpToolText): string[] {
  const same = (one: unknown, other: unknown) =>
    JSON.stringify(one ?? null) === JSON.stringify(other ?? null)
  return [
    same(was.title, now.title) ? null : 'its title',
    same(was.description, now.description) ? null : 'its description',
    same(was.input_schema, now.input_schema) ? null : 'its arguments',
    was.app_only === now.app_only ? null : 'who may call it',
  ].filter((part) => part !== null)
}

function WhatChanged({ tool }: { tool: McpConnectorTool }) {
  if (!tool.was) {
    return (
      <p className="text-warning">
        Its service changed it since you allowed it. What it said then was not kept, so read it as
        new.
      </p>
    )
  }
  const parts = changedParts(tool.was, tool)
  if (parts.length === 0) {
    return (
      <p className="text-warning">
        Its service changed something about it that the agent is not given, so it is not shown here.
        What the agent is given is the same as when you allowed it.
      </p>
    )
  }
  return (
    <>
      <p className="text-warning">Its service changed {parts.join(' and ')}.</p>
      <div>
        <p>
          When you allowed it
          {parts.includes('its title') ? `, titled "${tool.was.title || tool.name}"` : null}:
        </p>
        <ToldText told={tool.was} />
      </div>
      <p>Now:</p>
    </>
  )
}

/**
 * Desktop: what the agent is told of a tool, so that the trader allows words
 * they can read. Folded, except where a change waits for them. The agent is
 * not told of a tool kept for the connector's own page, so its words are the
 * service's.
 */
export function McpToolDetails({ tool }: { tool: McpConnectorTool }) {
  const changed = tool.review === 'changed'
  const told = tool.input_schema !== null
  if (!told && !tool.locked) return null
  return (
    <details className="text-xs text-muted-foreground" open={changed}>
      <summary className="cursor-pointer">
        {tool.app_only ? 'What its service says about it' : 'What the agent is told about it'}
      </summary>
      <div className="mt-1 space-y-2">
        {tool.locked ? <p>{tool.locked}</p> : null}
        {changed ? <WhatChanged tool={tool} /> : null}
        {told ? <ToldText told={tool} /> : null}
      </div>
    </details>
  )
}
