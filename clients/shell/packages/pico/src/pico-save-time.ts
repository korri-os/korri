/**
 * When a save was made, in Pico's words. Its own module, importing nothing,
 * so the screen view and Pico's failure words (src/words/) can both use it
 * without importing each other.
 */
const MONTHS = ["JAN", "FEB", "MAR", "APR", "MAY", "JUN", "JUL", "AUG", "SEP", "OCT", "NOV", "DEC"]
const two = (n: number) => String(n).padStart(2, "0")

/** "OCT 21 09:18": when a side's session ended, by that device's clock.
 * Display only; Pico never compares it. */
export function picoSaveTime(at: number): string {
  const date = new Date(at)
  if (Number.isNaN(date.getTime())) return "--"
  return `${MONTHS[date.getMonth()] ?? ""} ${date.getDate()} ${two(date.getHours())}:${two(date.getMinutes())}`
}
