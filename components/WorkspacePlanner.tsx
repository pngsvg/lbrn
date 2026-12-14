"use client";

import { useEffect, useState } from "react";
import { Check, Plus, Trash2 } from "lucide-react";
import { AnimatePresence, MotionConfig, motion } from "motion/react";
import { displayFont, monoFont } from "@/lib/fonts";
import {
  DEFAULT_TASKS,
  TASK_CATEGORIES,
  TaskCategory,
  TaskFilter,
  WorkspaceTask,
  addTask,
  clearCompletedTasks,
  filterTasks,
  getTaskCounts,
  removeTask,
  toggleTask,
  validateTaskTitle,
} from "@/lib/tasks";
import { cn } from "@/lib/utils";

const STORAGE_KEY = "starter-workspace-tasks-v1";

const FILTERS: { id: TaskFilter; label: string }[] = [
  { id: "all", label: "All" },
  { id: "active", label: "Active" },
  { id: "completed", label: "Completed" },
];

export default function WorkspacePlanner() {
  const [tasks, setTasks] = useState<WorkspaceTask[]>(DEFAULT_TASKS);
  const [hydrated, setHydrated] = useState(false);
  const [title, setTitle] = useState("");
  const [category, setCategory] = useState<TaskCategory>("Feature");
  const [filter, setFilter] = useState<TaskFilter>("all");
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    try {
      const saved = window.localStorage.getItem(STORAGE_KEY);
      if (saved) {
        const parsed = JSON.parse(saved) as WorkspaceTask[];
        if (Array.isArray(parsed)) {
          setTasks(parsed);
        }
      }
    } catch {
      // Ignore storage read issues and retain default seed tasks
    } finally {
      setHydrated(true);
    }
  }, []);

  useEffect(() => {
    if (!hydrated) return;
    try {
      window.localStorage.setItem(STORAGE_KEY, JSON.stringify(tasks));
    } catch {
      // Ignore storage write errors in restricted browsing modes
    }
  }, [tasks, hydrated]);

  const counts = getTaskCounts(tasks);
  const visibleTasks = filterTasks(tasks, filter);

  function handleSubmit(event: React.FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const validation = validateTaskTitle(title);
    if (!validation.ok) {
      setError(validation.error);
      return;
    }

    const id = `task-${Date.now()}-${Math.random().toString(36).slice(2, 7)}`;
    setTasks((prev) => addTask(prev, validation.title, category, id));
    setTitle("");
    setError(null);
  }

  return (
    <MotionConfig reducedMotion="user">
      <section
        id="checklist"
        aria-labelledby="checklist-heading"
        className="scroll-mt-24 border-t border-slate-200 bg-white py-16"
      >
        <div className="mx-auto max-w-6xl px-6">
          <div className="flex flex-col justify-between gap-6 pb-8 md:flex-row md:items-end">
            <div>
              <h2
                id="checklist-heading"
                className={`${displayFont.className} text-2xl font-bold tracking-tight text-slate-900 sm:text-3xl`}
              >
                Build Checklist
              </h2>
              <p className="mt-2 max-w-xl text-base text-slate-600">
                Track implementation steps as you build out pages, components,
                and API routes. Changes are saved locally in your browser.
              </p>
            </div>

            <div
              className={`${monoFont.className} flex items-center gap-3 text-xs text-slate-600 tabular-nums`}
              data-testid="task-summary"
            >
              <span>{counts.total} total</span>
              <span aria-hidden="true">·</span>
              <span>{counts.active} active</span>
              <span aria-hidden="true">·</span>
              <span>{counts.completed} completed</span>
            </div>
          </div>

          <div className="grid gap-10 lg:grid-cols-12">
            <div className="lg:col-span-5">
              <form
                onSubmit={handleSubmit}
                noValidate
                className="rounded-xl border border-slate-200 bg-slate-50/70 p-6"
              >
                <div className="space-y-5">
                  <div>
                    <label
                      htmlFor="new-task-input"
                      className="block text-sm font-medium text-slate-800"
                    >
                      Task description
                    </label>
                    <input
                      id="new-task-input"
                      name="title"
                      type="text"
                      value={title}
                      onChange={(e) => {
                        setTitle(e.target.value);
                        if (error) setError(null);
                      }}
                      placeholder="e.g., Add responsive navigation drawer"
                      aria-invalid={error ? "true" : "false"}
                      aria-describedby={error ? "task-input-error" : undefined}
                      className="mt-2 block w-full scroll-mt-28 rounded-lg border border-slate-300 bg-white px-3.5 py-2.5 text-sm text-slate-900 placeholder:text-slate-400 focus:border-blue-700 focus:outline-none focus:ring-2 focus:ring-blue-700/15"
                    />
                    {error ? (
                      <p
                        id="task-input-error"
                        role="alert"
                        className="mt-2 text-xs font-medium text-red-700"
                      >
                        {error}
                      </p>
                    ) : null}
                  </div>

                  <div>
                    <label
                      htmlFor="task-category-select"
                      className="block text-sm font-medium text-slate-800"
                    >
                      Area
                    </label>
                    <select
                      id="task-category-select"
                      name="category"
                      value={category}
                      onChange={(e) =>
                        setCategory(e.target.value as TaskCategory)
                      }
                      className="mt-2 block w-full rounded-lg border border-slate-300 bg-white px-3.5 py-2.5 text-sm text-slate-900 focus:border-blue-700 focus:outline-none focus:ring-2 focus:ring-blue-700/15"
                    >
                      {TASK_CATEGORIES.map((item) => (
                        <option key={item} value={item}>
                          {item}
                        </option>
                      ))}
                    </select>
                  </div>

                  <button
                    type="submit"
                    className="inline-flex min-h-11 w-full items-center justify-center gap-2 whitespace-nowrap rounded-lg bg-blue-700 px-4 py-2.5 text-sm font-medium text-white transition-colors duration-150 hover:bg-blue-800 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-blue-700"
                  >
                    <Plus className="h-4 w-4" aria-hidden="true" />
                    Add Task
                  </button>
                </div>
              </form>
            </div>

            <div className="lg:col-span-7">
              <div className="flex flex-wrap items-center justify-between gap-4 border-b border-slate-200 pb-4">
                <div
                  role="group"
                  aria-label="Filter tasks"
                  className="inline-flex items-center gap-1 rounded-lg bg-slate-100 p-1"
                >
                  {FILTERS.map((item) => {
                    const active = filter === item.id;
                    return (
                      <button
                        key={item.id}
                        type="button"
                        onClick={() => setFilter(item.id)}
                        aria-pressed={active}
                        className={cn(
                          "min-h-9 shrink-0 whitespace-nowrap rounded-md px-3.5 py-1.5 text-xs font-medium transition-colors duration-150",
                          active
                            ? "bg-white text-slate-900 shadow-xs"
                            : "text-slate-600 hover:text-slate-900"
                        )}
                      >
                        {item.label}
                      </button>
                    );
                  })}
                </div>

                {counts.completed > 0 ? (
                  <button
                    type="button"
                    onClick={() => setTasks((prev) => clearCompletedTasks(prev))}
                    className="min-h-9 shrink-0 whitespace-nowrap text-xs font-medium text-slate-600 underline-offset-4 transition-colors hover:text-slate-900 hover:underline"
                  >
                    Clear completed ({counts.completed})
                  </button>
                ) : null}
              </div>

              {visibleTasks.length === 0 ? (
                <div className="py-12 text-center">
                  <p className="text-sm font-medium text-slate-700">
                    No tasks match this view.
                  </p>
                  <p className="mt-1 text-xs text-slate-500">
                    Add a task on the left or switch filters to see other items.
                  </p>
                </div>
              ) : (
                <ul
                  data-testid="task-list"
                  className="divide-y divide-slate-200"
                >
                  <AnimatePresence initial={false}>
                    {visibleTasks.map((task) => (
                      <motion.li
                        key={task.id}
                        initial={{ opacity: 0, y: -6 }}
                        animate={{ opacity: 1, y: 0 }}
                        exit={{ opacity: 0, y: -4 }}
                        transition={{ duration: 0.16, ease: [0.16, 1, 0.3, 1] }}
                        className="flex items-start justify-between gap-4 py-4"
                      >
                        <div className="flex min-w-0 items-start gap-3.5">
                          <button
                            type="button"
                            role="checkbox"
                            aria-checked={task.completed}
                            aria-label={`${task.completed ? "Mark incomplete" : "Mark complete"} '${task.title}'`}
                            onClick={() =>
                              setTasks((prev) => toggleTask(prev, task.id))
                            }
                            className={cn(
                              "mt-0.5 flex h-5 w-5 shrink-0 items-center justify-center rounded border transition-colors duration-150 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-blue-700",
                              task.completed
                                ? "border-blue-700 bg-blue-700 text-white"
                                : "border-slate-300 bg-white text-transparent hover:border-slate-500"
                            )}
                          >
                            <Check className="h-3.5 w-3.5" aria-hidden="true" />
                          </button>

                          <div className="min-w-0">
                            <p
                              className={cn(
                                "text-sm font-medium leading-snug text-slate-900",
                                task.completed && "text-slate-400 line-through"
                              )}
                            >
                              {task.title}
                            </p>
                            <div className="mt-1 flex items-center gap-2 text-xs text-slate-500">
                              <span>{task.category}</span>
                              <span aria-hidden="true">·</span>
                              <span>{task.createdAt}</span>
                              <span aria-hidden="true">·</span>
                              <span>
                                {task.completed ? "Completed" : "In progress"}
                              </span>
                            </div>
                          </div>
                        </div>

                        <button
                          type="button"
                          aria-label={`Delete '${task.title}'`}
                          onClick={() =>
                            setTasks((prev) => removeTask(prev, task.id))
                          }
                          className="flex h-9 w-9 shrink-0 items-center justify-center rounded-lg text-slate-400 transition-colors duration-150 hover:bg-slate-100 hover:text-red-700 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-blue-700"
                        >
                          <Trash2 className="h-4 w-4" aria-hidden="true" />
                        </button>
                      </motion.li>
                    ))}
                  </AnimatePresence>
                </ul>
              )}
            </div>
          </div>
        </div>
      </section>
    </MotionConfig>
  );
}
