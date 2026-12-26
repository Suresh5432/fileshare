-- Browsers with the Nearby page open, and the sealed messages they pass to set up a
-- transfer. Rows last under a minute without being renewed. Unlogged: nothing here is
-- worth keeping after a crash, or a trace in the write-ahead log.
CREATE UNLOGGED TABLE IF NOT EXISTS nearby_peers (
    peer_id TEXT PRIMARY KEY,
    token_hash BYTEA NOT NULL UNIQUE,
    name TEXT NOT NULL,
    public_key TEXT NOT NULL,
    -- Keyed hashes of the network address and of the room code.
    network BYTEA,
    room BYTEA,
    user_id TEXT,
    device_id TEXT,
    -- The devices of this one's contacts.
    known TEXT[] NOT NULL,
    expires_at TIMESTAMPTZ NOT NULL
);
CREATE INDEX IF NOT EXISTS nearby_peers_expiry ON nearby_peers (expires_at);
CREATE INDEX IF NOT EXISTS nearby_peers_network ON nearby_peers (network);
CREATE INDEX IF NOT EXISTS nearby_peers_room ON nearby_peers (room);
CREATE INDEX IF NOT EXISTS nearby_peers_device ON nearby_peers (device_id);
CREATE INDEX IF NOT EXISTS nearby_peers_user ON nearby_peers (user_id);

CREATE UNLOGGED TABLE IF NOT EXISTS nearby_messages (
    message_id BIGSERIAL PRIMARY KEY,
    recipient TEXT NOT NULL REFERENCES nearby_peers (peer_id) ON DELETE CASCADE,
    sender TEXT NOT NULL,
    body TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS nearby_messages_recipient ON nearby_messages (recipient, message_id);
