import { ArrowRight } from "lucide-react";
import Header from "@/components/Header";
import WorkspacePlanner from "@/components/WorkspacePlanner";
import { displayFont, monoFont } from "@/lib/fonts";

const PROJECT_DIRECTORIES = [
  {
    index: "01.",
    path: "app/",
    title: "App Router",
    description:
      "Server Components, root metadata, global Tailwind v4 styles, and server-side API route handlers.",
  },
  {
    index: "02.",
    path: "components/",
    title: "UI Components",
    description:
      "Focused client and server modules separated cleanly from page orchestration.",
  },
  {
    index: "03.",
    path: "lib/",
    title: "Logic & Tests",
    description:
      "Pure TypeScript state transformations, typography configuration, and Node unit tests.",
  },
];

export default function HomePage() {
  return (
    <div className="flex min-h-screen flex-col">
      <Header />

      <main className="flex-1">
        <section id="overview" className="scroll-mt-24 py-20 sm:py-28">
          <div className="mx-auto max-w-6xl px-6">
            <div className="max-w-3xl">
              <p className="text-sm font-medium text-blue-700">
                Next.js App Router · Port 3000
              </p>
              <h1
                className={`${displayFont.className} mt-4 text-balance text-4xl font-bold tracking-tight text-slate-900 sm:text-5xl lg:text-6xl`}
              >
                Your development server is configured and running.
              </h1>
              <p className="mt-6 max-w-2xl text-base leading-relaxed text-slate-600 sm:text-lg">
                This workspace has been initialized with Next.js 15, TypeScript,
                Tailwind CSS v4, and modular client and server components so you
                can start building immediately.
              </p>
              <div className="mt-8 flex flex-wrap items-center gap-4">
                <a
                  href="#checklist"
                  className="inline-flex min-h-11 shrink-0 items-center gap-2 whitespace-nowrap rounded-lg bg-blue-700 px-5 py-2.5 text-sm font-medium text-white transition-colors duration-150 hover:bg-blue-800 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-blue-700"
                >
                  Open Build Checklist
                  <ArrowRight className="h-4 w-4" aria-hidden="true" />
                </a>
                <a
                  href="#structure"
                  className="inline-flex min-h-11 shrink-0 items-center whitespace-nowrap rounded-lg border border-slate-300 bg-white px-5 py-2.5 text-sm font-medium text-slate-800 transition-colors duration-150 hover:border-slate-400 hover:bg-slate-50 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-blue-700"
                >
                  Inspect Project Structure
                </a>
              </div>
            </div>
          </div>
        </section>

        <WorkspacePlanner />

        <section
          id="structure"
          aria-labelledby="structure-heading"
          className="scroll-mt-24 border-t border-slate-200 bg-slate-50 py-16"
        >
          <div className="mx-auto max-w-6xl px-6">
            <div className="max-w-2xl">
              <h2
                id="structure-heading"
                className={`${displayFont.className} text-2xl font-bold tracking-tight text-slate-900 sm:text-3xl`}
              >
                Project Structure
              </h2>
              <p className="mt-2 text-base text-slate-600">
                Organized into dedicated folders for routing, interface
                components, and testable application logic.
              </p>
            </div>

            <div className="mt-10 grid gap-6 md:grid-cols-3">
              {PROJECT_DIRECTORIES.map((dir) => (
                <article
                  key={dir.path}
                  className="rounded-xl border border-slate-200 bg-white p-6"
                >
                  <div className="flex items-baseline justify-between gap-4">
                    <h3
                      className={`${displayFont.className} text-base font-semibold text-slate-900`}
                    >
                      {dir.index} {dir.title}
                    </h3>
                    <code
                      className={`${monoFont.className} shrink-0 text-xs text-slate-500`}
                    >
                      {dir.path}
                    </code>
                  </div>
                  <p className="mt-3 text-sm leading-relaxed text-slate-600">
                    {dir.description}
                  </p>
                </article>
              ))}
            </div>
          </div>
        </section>
      </main>

      <footer className="border-t border-slate-200 bg-white py-8">
        <div className="mx-auto flex max-w-6xl flex-col items-start justify-between gap-4 px-6 text-xs text-slate-500 sm:flex-row sm:items-center">
          <p>Starter Workspace · Next.js App Router</p>
          <div className="flex items-center gap-6">
            <a href="#overview" className="transition-colors hover:text-slate-900">
              Overview
            </a>
            <a
              href="#checklist"
              className="transition-colors hover:text-slate-900"
            >
              Checklist
            </a>
            <a
              href="#structure"
              className="transition-colors hover:text-slate-900"
            >
              Project Files
            </a>
          </div>
        </div>
      </footer>
    </div>
  );
}
