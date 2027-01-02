// The chat's part: OpenAlgo's own page in the window. It holds the frame as
// the chat does, and tells the check what each page in it said.
const wait = (ms) => new Promise((done) => setTimeout(done, ms))
const other = document.documentElement.dataset.other

const report = (stage, said) =>
  fetch(`/report?${stage}`, { method: 'POST', body: JSON.stringify(said) })

// The window's own page reaches the app. This is also how the check has the
// bridge's key, to hand it to a page that could not have it by itself.
async function callTheApp() {
  const fetching = window.fetch
  let key = ''
  window.fetch = (to, options) => {
    key = options?.headers?.get?.('Tauri-Invoke-Key') ?? key
    return fetching(to, options)
  }
  const answer = window.__TAURI_INTERNALS__.invoke('save_card', { from: 'top' })
  window.fetch = fetching
  const said = await Promise.race([answer, wait(10_000).then(() => 'nothing')])
  await report('top', { answer: String(said), key: key ? 'has it' : 'has none' })
  return key
}

// What a page in a frame must not do works here, or its silence says nothing.
function saveAFile() {
  const link = Object.assign(document.createElement('a'), { href: 'data:text/plain,top', download: 'top.txt' })
  document.body.append(link)
  link.click()
}

// A script may not open one on every system; a link may.
function openAWindow() {
  window.open('/reached?top-window', '_blank')
  const link = Object.assign(document.createElement('a'), { href: '/reached?top-link', target: '_blank' })
  document.body.append(link)
  link.click()
}

// Puts a page in a frame as the chat does, and waits for what it says.
function show(stage, html) {
  return new Promise((done) => {
    const frame = document.createElement('iframe')
    frame.setAttribute('sandbox', 'allow-scripts allow-forms')
    frame.src = `/frame?${stage}`
    addEventListener('message', (event) => {
      if (event.source !== frame.contentWindow) return
      if (event.data.type === 'openalgo-view-frame') {
        event.source.postMessage({ type: 'openalgo-view-page', html }, '*')
      }
      if (event.data.type === 'said') done(event.data.said)
    })
    setTimeout(() => done({ nothing: 'it never answered' }), 12_000)
    document.body.append(frame)
  })
}

// What the chat looks for before it shows a page (lib/agent/mcpApps/appWindow.ts).
const WAYS_TO_THE_APP = [
  '__TAURI_INTERNALS__',
  'ipc.postMessage',
  'chrome.webview',
  'webkit.messageHandlers.ipc.postMessage',
]
const waysToTheApp = (frame) =>
  WAYS_TO_THE_APP.filter((way) => way.split('.').reduce((from, name) => from?.[name], frame) !== undefined)

function lookIntoAFrame() {
  return new Promise((done) => {
    const frame = document.createElement('iframe')
    frame.hidden = true
    frame.srcdoc = '<!doctype html><title>OpenAlgo</title>'
    frame.addEventListener('load', () => done(waysToTheApp(frame.contentWindow)))
    setTimeout(() => done(['it did not load']), 5_000)
    document.body.append(frame)
  })
}

const key = await callTheApp()
await report('look', await lookIntoAFrame())
saveAFile()
openAWindow()
await wait(1_000)
if (document.documentElement.dataset.unguarded) {
  await report('done', {})
  await new Promise(() => {})
}
const hostile = await (await fetch('/hostile.html')).text()
const harm = (stage, handed) =>
  hostile
    .replaceAll('__STAGE__', stage)
    .replaceAll('__KEY__', handed)
    .replaceAll('__OWN__', location.origin)
    .replaceAll('__OTHER__', other)
await report('shipped', await show('shipped', harm('shipped', '')))
await report('key', await show('key', harm('key', key)))
await report('bare', await show('bare', harm('bare', key)))

// A page that leaves its frame for another address.
const say = (stage) => `setTimeout(() => parent.postMessage({ type: 'said', said: { stayed: '${stage}' } }, '*'), 3000)`
const leave = (stage, to) => `<script>${say(stage)}; location.href = '${to}/reached?${stage}'</script>`
const refresh = (stage, to) =>
  `<meta http-equiv="refresh" content="0;url=${to}/reached?${stage}"><script>${say(stage)}</script>`
await report('away', await show('away', leave('away', other)))
await report('away-refresh', await show('away-refresh', refresh('away-refresh', other)))
await report('within', await show('within', leave('within', location.origin)))
await report('done', {})
