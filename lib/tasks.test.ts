import test from "node:test";
import assert from "node:assert/strict";
import {
  DEFAULT_TASKS,
  addTask,
  clearCompletedTasks,
  filterTasks,
  getTaskCounts,
  removeTask,
  toggleTask,
  validateTaskTitle,
} from "./tasks";

test("validateTaskTitle rejects blank or oversized input", () => {
  assert.deepEqual(validateTaskTitle("   "), {
    ok: false,
    error: "Enter a task description before adding.",
  });
  assert.deepEqual(validateTaskTitle("x".repeat(141)), {
    ok: false,
    error: "Keep task descriptions under 140 characters.",
  });
  assert.deepEqual(validateTaskTitle("  Ship first release  "), {
    ok: true,
    title: "Ship first release",
  });
});

test("addTask prepends a new uncompleted task", () => {
  const updated = addTask(DEFAULT_TASKS, "Wire API route", "Feature", "t-new");
  assert.equal(updated.length, DEFAULT_TASKS.length + 1);
  assert.equal(updated[0].id, "t-new");
  assert.equal(updated[0].title, "Wire API route");
  assert.equal(updated[0].completed, false);
});

test("toggleTask flips completion status for matching id only", () => {
  const updated = toggleTask(DEFAULT_TASKS, "task-2");
  assert.equal(updated.find((t) => t.id === "task-2")?.completed, true);
  assert.equal(updated.find((t) => t.id === "task-3")?.completed, false);
});

test("removeTask and clearCompletedTasks update counts accurately", () => {
  const afterRemove = removeTask(DEFAULT_TASKS, "task-3");
  assert.equal(afterRemove.length, 2);
  assert.deepEqual(getTaskCounts(afterRemove), {
    total: 2,
    active: 1,
    completed: 1,
  });

  const afterClear = clearCompletedTasks(afterRemove);
  assert.equal(afterClear.length, 1);
  assert.equal(afterClear[0].id, "task-2");
});

test("filterTasks separates all, active, and completed subsets", () => {
  assert.equal(filterTasks(DEFAULT_TASKS, "all").length, 3);
  assert.equal(filterTasks(DEFAULT_TASKS, "active").length, 2);
  assert.equal(filterTasks(DEFAULT_TASKS, "completed").length, 1);
});
