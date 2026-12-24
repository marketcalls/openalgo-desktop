import { BookOpen, Github, type LucideIcon, MessageCircle } from 'lucide-react'
import { Footer } from '@/components/layout/Footer'
import { HairlineGrid } from '@/components/public/HairlineGrid'
import { PublicHeader } from '@/components/public/PublicHeader'
import {
  DISPLAY,
  GUTTER,
  ICON_BOX,
  RULE,
  SECTION_Y,
  TEXT_LINK,
  TILE,
  TITLE_LARGE,
} from '@/components/public/publicStyles'
import {
  Accordion,
  AccordionContent,
  AccordionItem,
  AccordionTrigger,
} from '@/components/ui/accordion'
import { Button } from '@/components/ui/button'
import { BROKER_COUNT, brokerNamesSentence } from '@/lib/brokerCatalog'
import { cn } from '@/lib/utils'

const faqData = [
  {
    category: 'General',
    description: 'Basic information about OpenAlgo',
    questions: [
      {
        question: 'What is OpenAlgo?',
        // Desktop: the count and the list come from the broker catalogue.
        answer: `OpenAlgo is an open-source trading ecosystem on your own computer that provides a unified API layer across ${BROKER_COUNT} broker plugins, Indian brokers and crypto exchanges alike. It enables seamless integration with TradingView, Amibroker, Excel, Python, AI assistants through MCP, and coding agents such as Claude Code, Codex, Antigravity and OpenCode, allowing traders to automate their trading strategies without being locked into a single broker.`,
      },
      {
        question: 'Which brokers are supported?',
        answer: `OpenAlgo supports ${BROKER_COUNT} broker plugins: ${brokerNamesSentence()}. Delta Exchange and CoinDCX are crypto exchanges; the rest are Indian brokers. New brokers are being added regularly.`,
      },
      {
        question: 'What are the system requirements?',
        answer:
          // Desktop: the app is installed, not deployed; no Python or Node.js is needed.
          // Raspberry Pi is not supported (2026-10-16); Pi users run OpenAlgo web.
          'OpenAlgo Desktop runs on Windows 10/11 (x64, and ARM64 on Windows 11), macOS 13.3 or later (Intel and Apple Silicon) and 64-bit Linux (x64 or ARM64). It does not support Raspberry Pi: run OpenAlgo web on your Pi instead. Install it like any other app; there is nothing else to set up. We recommend at least 4GB RAM and a stable internet connection.',
      },
      {
        question: 'Where does OpenAlgo Desktop run?',
        answer:
          // Desktop: single-user app on the trader's own computer.
          'OpenAlgo Desktop runs on your own computer, for one user. Every setting and credential is entered inside the app. To run OpenAlgo on a VPS or in the cloud for round-the-clock access, use OpenAlgo web instead.',
      },
    ],
  },
  {
    category: 'Costs & Security',
    description: 'Pricing, security, and compliance details',
    questions: [
      {
        question: 'What are the costs involved?',
        answer:
          'OpenAlgo is completely free and open-source under the AGPL license. There are no licensing fees, subscription costs, or hidden charges. You only pay for your hosting infrastructure (if using cloud/VPS) and standard brokerage charges from your broker. Self-hosting on your own computer is completely free.',
      },
      {
        question: 'How secure is OpenAlgo?',
        answer:
          // Desktop: the web's answer said "HTTPS for all communications"; the
          // desktop serves plain HTTP and WebSocket, so it says which link is
          // encrypted and which is not, as Server Settings does (NEW-SEC-03).
          "OpenAlgo Desktop keeps your broker credentials, API key and two-factor secret encrypted on your computer, locked with your OpenAlgo password. Its connections to your broker use the broker's own secure (https and wss) addresses. The app itself serves your browser and your tools over plain http and ws on this computer (127.0.0.1), which never leaves the machine. If you allow access from other devices in Server Settings, that traffic is not encrypted: use it only on a network you trust, or reach OpenAlgo through a tunnel with https. It also uses CSRF protection, rate limiting and secure sessions. Use a strong password and turn on two-factor login.",
      },
      {
        question: 'Why do I need to login daily?',
        answer:
          'Daily login is required by Indian brokers for security compliance. Broker sessions typically expire at the end of each trading day or after a set period (usually around 3 AM IST). This is a regulatory requirement, not an OpenAlgo limitation. The platform makes re-authentication quick and easy with TOTP support for most brokers.',
      },
    ],
  },
  {
    category: 'Features & Integration',
    description: 'Platform capabilities and integrations',
    questions: [
      {
        question: 'Which platforms can I integrate with OpenAlgo?',
        answer:
          'OpenAlgo integrates with TradingView (via webhooks), Amibroker (via AFL), GoCharting, ChartInk, MetaTrader, Excel, Google Sheets, Python, Node.js, Go, N8N, and any platform that can send HTTP webhooks. You can also use the REST API directly from any programming language.',
      },
      {
        question: 'Does OpenAlgo support sandbox trading?',
        answer:
          'Yes! OpenAlgo includes an Analyzer/Sandbox mode with sandbox capital of Rs. 1 Crore. This allows you to test strategies in a realistic environment with proper margin calculations, auto square-off at exchange timings, and complete isolation from live trading. Perfect for testing before going live.',
      },
      {
        question: 'Can I run multiple strategies simultaneously?',
        answer:
          'Yes, OpenAlgo supports running multiple strategies simultaneously. You can create different webhook endpoints for different strategies, manage them independently, and monitor their performance through the dashboard. The Action Center allows you to control execution modes for each strategy.',
      },
      {
        question: 'Does OpenAlgo provide real-time market data?',
        answer:
          'Yes, OpenAlgo includes a unified WebSocket server that streams real-time market data from your broker. This data is used for live position tracking, P&L updates, and can be accessed by your strategies. The data is normalized across all brokers for consistent handling.',
      },
    ],
  },
  {
    category: 'Licensing & Usage',
    description: 'License terms and usage guidelines',
    questions: [
      {
        question: 'How is OpenAlgo licensed?',
        answer: (
          <>
            OpenAlgo is open source under the AGPL 3.0 license, and using it is free, including for
            commercial trading. What you may change, host, rebrand or charge for, what you must
            share, and when a commercial license applies are all answered on the licensing page:{' '}
            <a
              href="https://openalgo.in/licensing"
              target="_blank"
              rel="noopener noreferrer"
              className={TEXT_LINK}
            >
              openalgo.in/licensing
            </a>
            .
          </>
        ),
      },
      {
        question: 'Can I use OpenAlgo with AI agents?',
        answer:
          'Yes. The built-in Agent runs on the coding agents you already use: Claude Code, Codex, Antigravity, OpenCode and Grok Build, or on an API model of your choice. The OpenAlgo MCP server connects Claude, Cursor, Windsurf and ChatGPT to your account, and the REST API works from any assistant, chatbot or automated system.',
      },
    ],
  },
]

const HELP: { icon: LucideIcon; title: string; text: string; action: string; href: string }[] = [
  {
    icon: BookOpen,
    title: 'Documentation',
    text: 'Comprehensive guides and API references',
    action: 'Read Docs',
    href: 'https://docs.openalgo.in',
  },
  {
    icon: MessageCircle,
    title: 'Discord Community',
    text: 'Join our active community for support',
    action: 'Join Discord',
    href: 'https://openalgo.in/discord',
  },
  {
    icon: Github,
    title: 'GitHub',
    text: 'Report issues or contribute to the project',
    action: 'View GitHub',
    href: 'https://github.com/marketcalls/openalgo',
  },
]

export default function Faq() {
  return (
    <div className="flex min-h-screen flex-col bg-surface">
      <PublicHeader page="faq" />

      <main className="flex-1">
        <div className={cn('border-b border-line', GUTTER, SECTION_Y, RULE)}>
          <h1 className={cn(DISPLAY, 'mb-2 text-foreground md:mb-3')}>
            Frequently Asked Questions
          </h1>
          <p className="text-sm leading-5 text-text-2 md:text-base md:leading-6">
            Find answers to common questions about OpenAlgo, its features, security, and licensing.
          </p>
        </div>

        {/* Four short lists side by side from 768, so every question shows without scrolling. */}
        <HairlineGrid className="md:grid-cols-2">
          {faqData.map((category) => (
            <div key={category.category} className={cn(TILE, 'flex flex-col')}>
              <div
                className={cn(
                  'border-b border-line bg-canvas py-4 md:bg-transparent md:py-5 xl:py-6',
                  GUTTER,
                  RULE
                )}
              >
                <div className="text-lg leading-7 font-semibold text-foreground">
                  {category.category}
                </div>
                <div className="text-sm leading-5 text-text-2">{category.description}</div>
              </div>
              {/* The last row's rule lands on the tile's own, so a full column shows one line. */}
              <Accordion type="single" collapsible className="-mb-px w-full">
                {category.questions.map((faq, index) => (
                  <AccordionItem
                    key={faq.question}
                    value={`${category.category}-${index}`}
                    className="relative last:border-b data-[state=open]:before:absolute data-[state=open]:before:inset-y-0 data-[state=open]:before:left-0 data-[state=open]:before:w-0.5 data-[state=open]:before:bg-brand"
                  >
                    <AccordionTrigger
                      className={cn(
                        'min-h-14 rounded-none text-left text-base leading-6 focus-visible:-outline-offset-2 md:max-xl:min-h-12 md:max-xl:text-sm md:max-xl:leading-5',
                        GUTTER
                      )}
                    >
                      {faq.question}
                    </AccordionTrigger>
                    <AccordionContent
                      className={cn('max-w-[45rem] xl:text-base xl:leading-6', GUTTER)}
                    >
                      {faq.answer}
                    </AccordionContent>
                  </AccordionItem>
                ))}
              </Accordion>
            </div>
          ))}
        </HairlineGrid>

        <div
          className={cn('border-b border-line pt-8 pb-6 md:pt-10 md:pb-8 xl:pt-12', GUTTER, RULE)}
        >
          <h2 className={cn(TITLE_LARGE, 'text-foreground')}>Need More Help?</h2>
        </div>
        <HairlineGrid className="md:grid-cols-3">
          {HELP.map((help) => (
            <div
              key={help.title}
              className={cn(
                TILE,
                'grid grid-cols-[auto_1fr] gap-x-4 gap-y-4 py-6 md:flex md:flex-col md:items-start md:gap-0 xl:py-8',
                GUTTER
              )}
            >
              <div className={cn(ICON_BOX, 'md:mb-6')}>
                <help.icon aria-hidden="true" className="size-4" />
              </div>
              <div className="min-w-0 md:mb-4">
                <div className="text-base leading-6 font-semibold text-foreground md:text-lg md:leading-7">
                  {help.title}
                </div>
                <p className="text-sm leading-5 text-text-2">{help.text}</p>
              </div>
              <Button
                variant="outline"
                asChild
                className="col-span-2 max-md:h-11 max-md:w-full md:max-xl:h-9"
              >
                <a href={help.href} target="_blank" rel="noopener noreferrer">
                  {help.action}
                </a>
              </Button>
            </div>
          ))}
        </HairlineGrid>
      </main>

      <Footer />
    </div>
  )
}
