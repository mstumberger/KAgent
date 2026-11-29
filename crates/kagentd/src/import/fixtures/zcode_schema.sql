create table session (
  id text primary key, project_id text not null, workspace_id text, parent_id text, slug text not null, directory text not null,
  path text, title text not null, version text not null, share_url text, time_created integer not null, time_updated integer not null,
  time_compacting integer, time_archived integer, task_type text not null default 'interactive', time_deleted integer
);
create table message (id text primary key, session_id text not null references session(id), time_created integer not null, time_updated integer not null, data text not null, sequence integer);
create index message_session_time_created_id_idx on message(session_id, time_created, id);
create table part (id text primary key, message_id text not null references message(id), session_id text not null, time_created integer not null, time_updated integer not null, data text not null, sequence integer);
create index part_message_id_id_idx on part(message_id, id);
