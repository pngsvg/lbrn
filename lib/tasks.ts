export type TaskCategory = "Setup" | "Feature" | "Design" | "Testing";

export type TaskFilter = "all" | "active" | "completed";

export interface WorkspaceTask {
  id: string;
  title: string;
  category: TaskCategory;
  completed: boolean;
  createdAt: string;
}

export const TASK_CATEGORIES: readonly TaskCategory[] = [
  "Setup",
  "Feature",
  "Design",
  "Testing",
];

export const DEFAULT_TASKS: WorkspaceTask[] = [
  {
    id: "task-1",
    title: "Confirm local development server responds on port 3000",
    category: "Setup",
    completed: true,
    createdAt: "Step 01",
  },
  {
    id: "task-2",
    title: "Define application routes inside app/ and modular UI in components/",
    category: "Feature",
    completed: false,
    createdAt: "Step 02",
  },
  {
    id: "task-3",
    title: "Add business logic modules and unit tests inside lib/",
    category: "Testing",
    completed: false,
    createdAt: "Step 03",
  },
];

export type ValidationResult =
  | { ok: true; title: string }
  | { ok: false; error: string };

export function validateTaskTitle(raw: string): ValidationResult {
  const trimmed = raw.trim();
  if (trimmed.length === 0) {
    return { ok: false, error: "Enter a task description before adding." };
  }
  if (trimmed.length > 140) {
    return {
      ok: false,
      error: "Keep task descriptions under 140 characters.",
    };
  }
  return { ok: true, title: trimmed };
}

export function addTask(
  tasks: readonly WorkspaceTask[],
  title: string,
  category: TaskCategory,
  id: string,
  createdAt = "Added just now"
): WorkspaceTask[] {
  const nextTask: WorkspaceTask = {
    id,
    title,
    category,
    completed: false,
    createdAt,
  };
  return [nextTask, ...tasks];
}

export function toggleTask(
  tasks: readonly WorkspaceTask[],
  id: string
): WorkspaceTask[] {
  return tasks.map((task) =>
    task.id === id ? { ...task, completed: !task.completed } : task
  );
}

export function removeTask(
  tasks: readonly WorkspaceTask[],
  id: string
): WorkspaceTask[] {
  return tasks.filter((task) => task.id !== id);
}

export function clearCompletedTasks(
  tasks: readonly WorkspaceTask[]
): WorkspaceTask[] {
  return tasks.filter((task) => !task.completed);
}

export function filterTasks(
  tasks: readonly WorkspaceTask[],
  filter: TaskFilter
): WorkspaceTask[] {
  if (filter === "active") {
    return tasks.filter((task) => !task.completed);
  }
  if (filter === "completed") {
    return tasks.filter((task) => task.completed);
  }
  return [...tasks];
}

export function getTaskCounts(tasks: readonly WorkspaceTask[]): {
  total: number;
  active: number;
  completed: number;
} {
  let completed = 0;
  for (const task of tasks) {
    if (task.completed) {
      completed += 1;
    }
  }
  return {
    total: tasks.length,
    active: tasks.length - completed,
    completed,
  };
}
