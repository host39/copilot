// The empty main thread's greeting, by the local time of day.

/** "Good Morning" (5 to 12), "Good Afternoon" (12 to 18), else "Good Evening", with the name. */
export function greeting(now: Date, name: string): string {
  const hour = now.getHours();
  const part =
    hour >= 5 && hour < 12 ? "Morning" : hour >= 12 && hour < 18 ? "Afternoon" : "Evening";
  const who = name.trim();
  return who ? `Good ${part}, ${who}` : `Good ${part}`;
}
