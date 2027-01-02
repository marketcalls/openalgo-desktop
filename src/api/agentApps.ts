/**
 * A connector view's page and its calls, through `server/routes/agent/apps.rs`
 * (the web's `blueprints/agent_apps.py`).
 *
 * The page comes back as JSON and is written into the view's sandboxed frame
 * by the chat; it is never loaded as a page of OpenAlgo's own.
 */

import axios from 'axios'
import { webClient } from './client'

const APPS_BASE = '/agent/api/apps'

/**
 * Desktop: the frame one page runs in, sent with the policy of that page. The
 * web sends every page the same frame, with the widest policy.
 */
export function viewFramePath(conversationId: number, page: string): string {
  return `${APPS_BASE}/${conversationId}/${page}/frame`
}

/** A kept view page, as the chat writes it into the frame. */
export interface ViewPage {
  server: string
  uri: string
  html: string
  /** Hosts the page may talk to, of those it declared. */
  connect_domains: string[]
  /** Hosts the page may load from, of those it declared. */
  resource_domains: string[]
  /** Desktop: hosts it declared and does not get. OpenAlgo decides it where it sends the frame. */
  refused_domains: string[]
  /** The page asked for a border round it. */
  border: boolean
  /** The connector runs on this computer, so its loopback hosts are kept. */
  loopback: boolean
}

function strings(value: unknown): string[] {
  return Array.isArray(value)
    ? value.filter((item): item is string => typeof item === 'string')
    : []
}

function record(value: unknown): Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value)
    ? (value as Record<string, unknown>)
    : {}
}

export function readViewPage(value: unknown): ViewPage | null {
  const raw = record(value)
  if (typeof raw.html !== 'string' || typeof raw.server !== 'string') return null
  return {
    server: raw.server,
    uri: typeof raw.uri === 'string' ? raw.uri : '',
    html: raw.html,
    connect_domains: strings(raw.connect_domains),
    resource_domains: strings(raw.resource_domains),
    refused_domains: strings(raw.refused_domains),
    border: raw.border !== false,
    loopback: raw.loopback === true,
  }
}

/** The input and result one call gave its view. */
export interface ViewCall {
  input: Record<string, unknown>
  result: Record<string, unknown>
}

export class ViewPageError extends Error {
  readonly missing: boolean

  constructor(message: string, missing: boolean) {
    super(message)
    this.missing = missing
  }
}

function messageOf(data: unknown, fallback: string): string {
  const text = record(data).message
  return typeof text === 'string' && text ? text : fallback
}

function readViewCall(value: unknown): ViewCall | null {
  const raw = record(value)
  if (!('input' in raw) || !('result' in raw)) return null
  return { input: record(raw.input), result: record(raw.result) }
}

export function getViewPage(
  conversationId: number,
  page: string,
  signal?: AbortSignal
): Promise<ViewPage> {
  return getKept(`${APPS_BASE}/${conversationId}/${page}`, readViewPage, signal)
}

export function getViewCall(
  conversationId: number,
  call: string,
  signal?: AbortSignal
): Promise<ViewCall> {
  return getKept(`${APPS_BASE}/${conversationId}/calls/${call}`, readViewCall, signal)
}

async function getKept<T>(
  path: string,
  read: (value: unknown) => T | null,
  signal?: AbortSignal
): Promise<T> {
  try {
    const response = await webClient.get(path, { signal })
    const kept = read(record(response.data).data)
    if (!kept) throw new ViewPageError('This view could not be read.', false)
    return kept
  } catch (cause) {
    if (cause instanceof ViewPageError || axios.isCancel(cause)) throw cause
    if (axios.isAxiosError(cause) && cause.response) {
      const missing = cause.response.status === 404
      throw new ViewPageError(
        messageOf(cause.response.data, 'This view could not be loaded.'),
        missing
      )
    }
    throw new ViewPageError('OpenAlgo could not be reached to load this view.', false)
  }
}

export type ViewLinkOutcome = { ok: true; url: string } | { ok: false; message: string }

/**
 * Asks OpenAlgo about a link a view wants opened: the address to show and to
 * open, or why the trader is not asked. OpenAlgo knows each address it
 * answers at; this page knows only the one it was loaded from.
 */
export async function checkViewLink(
  conversationId: number,
  page: string,
  url: string
): Promise<ViewLinkOutcome> {
  try {
    const response = await webClient.post(`${APPS_BASE}/${conversationId}/link`, { page, url })
    const checked = record(record(response.data).data).url
    if (typeof checked === 'string' && checked) return { ok: true, url: checked }
    return { ok: false, message: 'OpenAlgo could not check this link.' }
  } catch (cause) {
    const body = axios.isAxiosError(cause) ? cause.response?.data : null
    return { ok: false, message: messageOf(body, 'OpenAlgo could not check this link.') }
  }
}

export interface ViewRpcRequest {
  page: string
  method: string
  params: Record<string, unknown>
  /** The trader's answer to the Ask first approval OpenAlgo opened for this call. */
  approval?: { id: string; approved: boolean }
}

export type ViewRpcOutcome =
  | { ok: true; result: unknown }
  | {
      ok: false
      status: number
      code: number
      message: string
      /** Ask first: the call waits for the trader, then is sent again with this approval's id. */
      approval?: { id: string; tool: string; title: string; arguments: Record<string, unknown> }
      /** The approval it was sent with had lapsed or was used; the view may ask again. */
      approvalClosed?: boolean
    }

export async function callViewRpc(
  conversationId: number,
  request: ViewRpcRequest
): Promise<ViewRpcOutcome> {
  try {
    const response = await webClient.post(`${APPS_BASE}/${conversationId}/rpc`, request)
    return { ok: true, result: record(response.data).data ?? {} }
  } catch (cause) {
    if (!axios.isAxiosError(cause) || !cause.response) {
      return { ok: false, status: 0, code: -32000, message: 'OpenAlgo could not be reached.' }
    }
    const body = record(cause.response.data)
    const code = typeof body.code === 'number' ? body.code : -32000
    const outcome: ViewRpcOutcome = {
      ok: false,
      status: cause.response.status,
      code,
      message: messageOf(body, 'OpenAlgo refused this request from the view.'),
    }
    if (body.approval_closed === true) outcome.approvalClosed = true
    if (
      body.needs_approval === true &&
      typeof body.tool === 'string' &&
      typeof body.approval_id === 'string'
    ) {
      outcome.approval = {
        id: body.approval_id,
        tool: body.tool,
        title: typeof body.title === 'string' ? body.title : '',
        arguments: record(body.arguments),
      }
    }
    return outcome
  }
}
