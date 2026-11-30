// The new chat screen's greeting, by the local time of day.

/** "Good morning" (5 to 12), "Good afternoon" (12 to 18), else "Good evening", with the name. */
export function greeting(now: Date, name: string): string {
  const hour = now.getHours();
  const part =
    hour >= 5 && hour < 12 ? "morning" : hour >= 12 && hour < 18 ? "afternoon" : "evening";
  const who = name.trim();
  return who ? `Good ${part}, ${who}` : `Good ${part}`;
}
