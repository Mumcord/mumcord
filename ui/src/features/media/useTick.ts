/**
 * The clock a media view uses to show how far it is (issue #163); recomputed every `ms`. `clock` is
 * the wall clock unless the view needs another one (the watch party runs on a monotonic clock).
 */
import { useEffect, useState } from "react";

export function useTick(ms = 1000, clock: () => number = Date.now): number {
  const [now, setNow] = useState(clock);
  useEffect(() => {
    const timer = window.setInterval(() => {
      setNow(clock());
    }, ms);
    return () => {
      window.clearInterval(timer);
    };
  }, [ms, clock]);
  return now;
}
