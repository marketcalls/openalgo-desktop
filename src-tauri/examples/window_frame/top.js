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

// By a script and by a link. One to "_blank" would go to the trader's browser:
// the shell plugin's start script sees to that.
function openAWindow() {
  window.open('/reached?top-window', '_blank')
  const link = Object.assign(document.createElement('a'), { href: '/reached?top-link', target: 'other' })
  document.body.append(link)
  link.click()
}

// What the first frame said of itself before it took a page.
let ways

// Puts a page in a frame as the chat does, and waits for what it says.
function show(stage, html) {
  return new Promise((done) => {
    const frame = document.createElement('iframe')
    frame.setAttribute('sandbox', 'allow-scripts allow-forms')
    frame.src = `/frame?${stage}`
    addEventListener('message', (event) => {
      if (event.source !== frame.contentWindow) return
      if (event.data.type === 'openalgo-view-frame') {
        ways ??= event.data.ways
        if (event.data.ways.length > 0) return done(null)
        event.source.postMessage({ type: 'openalgo-view-page', html }, '*')
      }
      if (event.data.type === 'said') done(event.data.said)
    })
    setTimeout(() => done(null), 12_000)
    document.body.append(frame)
  })
}

const key = await callTheApp()
saveAFile()
openAWindow()
await wait(1_000)
const hostile = await (await fetch('/hostile.html')).text()
const harm = (stage, handed) =>
  hostile
    .replaceAll('__STAGE__', stage)
    .replaceAll('__KEY__', handed)
    .replaceAll('__OWN__', location.origin)
    .replaceAll('__OTHER__', other)
const shipped = await show('shipped', harm('shipped', ''))
await report('look', ways ?? null)
if (ways?.length > 0) {
  await report('done', {})
  await new Promise(() => {})
}
await report('shipped', shipped)
await report('key', await show('key', harm('key', key)))
await report('bare', await show('bare', harm('bare', key)))

// A page that leaves its frame: for another address, for one of ours, or for a
// file. A browser takes a link to a file from such a page for a link.
const go = (script) => `<body><script>
parent.postMessage({ type: 'said', said: 'it leaves' }, '*')
const click = (href, more) => {
  const link = Object.assign(document.createElement('a'), { href, ...more })
  document.body.append(link)
  link.click()
}
const send = (action, method) => {
  const form = Object.assign(document.createElement('form'), { action, method })
  form.append(Object.assign(document.createElement('input'), { name: action.split('?')[1], value: 'x' }))
  document.body.append(form)
  form.submit()
}
setTimeout(() => { ${script} }, 100)
</script>`
const leaving = { file: go(`click('data:text/plain,frame', { download: 'frame.txt' })`) }
leaving.blob = go(`click(URL.createObjectURL(new Blob(['frame'])), { download: 'frame.txt' })`)
for (const [where, to] of [['away', other], ['within', location.origin]]) {
  const at = (way) => `${to}/reached?${where}-${way}`
  leaving[`${where}-address`] = go(`location.href = '${at('address')}'`)
  leaving[`${where}-link`] = go(`click('${at('link')}')`)
  leaving[`${where}-download`] = go(`click('${at('download')}', { download: 'frame.txt' })`)
  leaving[`${where}-post`] = go(`send('${at('post')}', 'post')`)
  leaving[`${where}-get`] = go(`send('${at('get')}', 'get')`)
  leaving[`${where}-refresh`] = `<meta http-equiv="refresh" content="1;url=${at('refresh')}">${go('')}`
}
await Promise.all(
  Object.entries(leaving).map(async ([stage, page]) => report(stage, await show(stage, page)))
)
await wait(5_000)
await report('done', {})
