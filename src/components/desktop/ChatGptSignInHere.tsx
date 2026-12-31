/**
 * What the ChatGPT plan's section says in a browser on another device.
 *
 * OpenAI's page returns to 127.0.0.1, which is OpenAlgo only on the computer
 * it runs on. The web offers its sign-in tool here; the desktop app does not,
 * because taking that upload needs a route anyone who can reach the app could
 * call, and this app's computer has a screen and a browser of its own. The
 * server build, which has neither, keeps the web's way.
 */
export function ChatGptSignInHere({ refusal }: { refusal: string | null }) {
  return (
    <div className="space-y-2 text-sm">
      <p className="font-medium">Sign in on the computer OpenAlgo runs on</p>
      {refusal ? <p>{refusal}</p> : null}
      <p className="text-muted-foreground">
        This browser is on another device. OpenAI's sign-in page can only hand a sign-in back to the
        computer OpenAlgo runs on. Open OpenAlgo there, go to AI settings, ChatGPT plan, and sign
        in. This page then shows the plan as signed in, and you can use it from here.
      </p>
    </div>
  )
}
