import { useEffect, useState, useSyncExternalStore } from "react";
import { newRoom } from "../lib/nearby.js";

/// Being seen nearby, and seeing who is, while `open` and not turned off. The `room` lets
/// whoever scans its code find this browser from another network.
export function useRadar(nearby, open) {
  const state = useSyncExternalStore(nearby.subscribe, nearby.getState, nearby.getState);
  const [wanted, setWanted] = useState(true);
  // Made in the page: the built HTML is the same for everyone.
  const [room, setRoom] = useState(null);
  useEffect(() => setRoom(newRoom()), []);
  useEffect(() => {
    if (!open || !wanted || !room) return undefined;
    nearby.visit({ mode: "anyone", room });
    return () => nearby.depart();
  }, [nearby, open, wanted, room]);
  return { ...state, wanted, setWanted, room, on: state.status === "on" };
}
