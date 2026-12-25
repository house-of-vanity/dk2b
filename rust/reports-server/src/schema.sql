CREATE TABLE IF NOT EXISTS dk2b_reports (
    seq bigserial UNIQUE NOT NULL, id text PRIMARY KEY, sender text NOT NULL,
    digest text NOT NULL, metadata json NOT NULL, received_at timestamptz NOT NULL DEFAULT now()
);
ALTER TABLE dk2b_reports ADD COLUMN IF NOT EXISTS review_index json;
CREATE TABLE IF NOT EXISTS dk2b_report_packets (
    report_id text NOT NULL REFERENCES dk2b_reports ON DELETE CASCADE,
    id bigint NOT NULL, session_id bigint NOT NULL, received_ms bigint NOT NULL,
    clock double precision, raw json NOT NULL, PRIMARY KEY(report_id,id)
);
CREATE INDEX IF NOT EXISTS dk2b_report_clock ON dk2b_report_packets(report_id,clock,id);
-- Existing JSON rows remain readable. New rows keep full snapshots compressed
-- across the receiver-to-database connection, not only in PostgreSQL TOAST.
ALTER TABLE dk2b_report_packets ADD COLUMN IF NOT EXISTS raw_gzip bytea;
CREATE TABLE IF NOT EXISTS dk2b_report_peers (
    seq bigserial PRIMARY KEY, report_id text NOT NULL REFERENCES dk2b_reports ON DELETE CASCADE,
    peer text NOT NULL, clock double precision NOT NULL, received_ms bigint NOT NULL, body json NOT NULL
);
CREATE INDEX IF NOT EXISTS dk2b_report_peer_clock ON dk2b_report_peers(report_id,peer,clock,seq);
CREATE TABLE IF NOT EXISTS dk2b_report_chat (
    seq bigserial PRIMARY KEY, report_id text NOT NULL, packet_id bigint NOT NULL,
    requested_clock double precision, question text NOT NULL, answer text NOT NULL DEFAULT '',
    status text NOT NULL, error text, FOREIGN KEY(report_id,packet_id) REFERENCES dk2b_report_packets(report_id,id) ON DELETE CASCADE
);
CREATE INDEX IF NOT EXISTS dk2b_report_chat_order ON dk2b_report_chat(report_id,seq);
CREATE UNIQUE INDEX IF NOT EXISTS dk2b_report_chat_active ON dk2b_report_chat(report_id) WHERE status='running';

-- Shared Buddy block codec. Legacy JSON and per-packet gzip remain readable.
CREATE TABLE IF NOT EXISTS dk2b_report_blocks(
    report_id text NOT NULL REFERENCES dk2b_reports ON DELETE CASCADE,
    block_no bigint NOT NULL, codec bigint NOT NULL, packet_count integer NOT NULL,
    data bytea NOT NULL, PRIMARY KEY(report_id,block_no)
);
ALTER TABLE dk2b_report_packets ADD COLUMN IF NOT EXISTS block_no bigint;
ALTER TABLE dk2b_report_packets ADD COLUMN IF NOT EXISTS block_slot smallint;

-- Accepted archives are durable before acknowledgement. The worker claims and
-- imports them later; a restart requeues any interrupted processing.
CREATE TABLE IF NOT EXISTS dk2b_report_inbox (
    id text PRIMARY KEY, sender text NOT NULL, digest text NOT NULL,
    header jsonb NOT NULL, payload bytea NOT NULL,
    state text NOT NULL DEFAULT 'queued' CHECK(state IN ('queued','processing','failed')),
    error text, received_at timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX IF NOT EXISTS dk2b_inbox_queue ON dk2b_report_inbox(received_at) WHERE state='queued';
