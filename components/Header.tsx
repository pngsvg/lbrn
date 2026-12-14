import { displayFont } from "@/lib/fonts";

export default function Header() {
  return (
    <header className="sticky top-0 z-20 border-b border-slate-200 bg-white/95 backdrop-blur">
      <div className="mx-auto flex max-w-6xl items-center justify-between gap-8 px-6 py-4">
        <a
          href="#overview"
          className={`${displayFont.className} shrink-0 whitespace-nowrap text-lg font-bold tracking-tight text-slate-900`}
        >
          Starter Workspace
        </a>

        <nav
          aria-label="Primary navigation"
          className="hidden items-center gap-7 text-sm font-medium text-slate-600 md:flex"
        >
          <a
            href="#overview"
            className="shrink-0 whitespace-nowrap transition-colors hover:text-slate-900"
          >
            Overview
          </a>
          <a
            href="#checklist"
            className="shrink-0 whitespace-nowrap transition-colors hover:text-slate-900"
          >
            Checklist
          </a>
          <a
            href="#structure"
            className="shrink-0 whitespace-nowrap transition-colors hover:text-slate-900"
          >
            Project Files
          </a>
        </nav>

        <div className="shrink-0">
          <a
            href="#new-task-input"
            className="inline-flex min-h-10 shrink-0 items-center justify-center whitespace-nowrap rounded-lg bg-blue-700 px-4 py-2 text-sm font-medium text-white transition-colors duration-150 hover:bg-blue-800 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-blue-700"
          >
            New Task
          </a>
        </div>
      </div>
    </header>
  );
}
