import { useEffect, useState, useSyncExternalStore } from "react";
import { keepVisibility, newRoom, visibility } from "../lib/nearby.js";

/// Being seen nearby, and seeing who is, while the account is `ready`, `open` and not turned off. The `room` lets
/// whoever scans or types its code find this browser from another network. While `sending`,
/// it can `seek` someone else's.
export function useRadar(nearby, ready, open, sending) {
  const state = useSyncExternalStore(nearby.subscribe, nearby.getState, nearby.getFirst);
  const [wanted, setWanted] = useState(true);
  const [visible, setVisible] = useState("anyone");
  const [sought, seek] = useState(null);
  // Made in the page: the built HTML is the same for everyone.
  const [room, setRoom] = useState(null);
  useEffect(() => {
    setVisible(visibility());
    setRoom(newRoom());
  }, []);
  const linked = state.peers.some(({ link }) => link === "connected");
  const where = sending && sought ? sought : room;
  // Where to be. It stays the same while connected, as moving would end that.
  const [at, setAt] = useState(null);
  useEffect(() => {
    if (linked || !where) return;
    setAt((now) => (now?.mode === visible && now.room === where ? now : { mode: visible, room: where }));
  }, [linked, visible, where]);
  // A connection lasts on every screen.
  const present = ready && (open || linked || state.returning);
  useEffect(() => {
    if (!present || !wanted || !at) return undefined;
    nearby.visit(at);
    return () => nearby.depart();
  }, [nearby, present, wanted, at]);
  const choose = (mode) => {
    keepVisibility(mode);
    setVisible(mode);
  };
  // While a file is still on its way, the people are those of the room before.
  const holders = sought && !linked && state.room === sought ? state.peers.filter(({ byCode }) => byCode) : [];
  return { ...state, holders, wanted, setWanted, visible, setVisible: choose, sought, seek, room, linked, on: state.status === "on" };
}
