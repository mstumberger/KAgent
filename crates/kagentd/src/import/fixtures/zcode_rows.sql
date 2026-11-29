insert into session (id, project_id, parent_id, slug, directory, title, version, time_created, time_updated, time_deleted) values
 ('ses_1', 'p1', null, 'a', '/home/me/code/parser', 'Port the parser', '1', 1700000000000, 1700000500000, null),
 ('ses_2', 'p1', null, 'b', '/home/me/code/other', 'Half broken', '1', 1700000600000, 1700000900000, null),
 ('ses_sub', 'p1', 'ses_1', 'c', '/home/me/code/parser', 'A subagent', '1', 1700000700000, 1700000800000, null),
 ('ses_gone', 'p1', null, 'd', '/home/me/code/old', 'Deleted', '1', 1600000000000, 1600000100000, 1600000200000);
insert into message (id, session_id, time_created, time_updated, data) values
 ('m1', 'ses_1', 1700000001000, 1700000001000, '{"role":"user","time":{"created":1700000001000},"agent":"build"}'),
 ('m2', 'ses_1', 1700000002000, 1700000002000, '{"role":"assistant","time":{"created":1700000002000}}'),
 ('m3', 'ses_1', 1700000003000, 1700000003000, '{"role":"user","time":{"created":1700000003000}}'),
 ('m4', 'ses_2', 1700000601000, 1700000601000, '{"role":"user"}'),
 ('m5', 'ses_2', 1700000602000, 1700000602000, 'this message data is not json'),
 ('m6', 'ses_sub', 1700000701000, 1700000701000, '{"role":"user"}');
insert into part (id, message_id, session_id, time_created, time_updated, data) values
 ('p1', 'm1', 'ses_1', 1700000001000, 1700000001000, '{"type":"text","text":"Port the parser to Rust"}'),
 ('p2', 'm2', 'ses_1', 1700000002001, 1700000002001, '{"type":"step-start"}'),
 ('p3', 'm2', 'ses_1', 1700000002002, 1700000002002, '{"type":"reasoning","text":"reasoning text of the model"}'),
 ('p4', 'm2', 'ses_1', 1700000002003, 1700000002003, '{"type":"text","text":"I will start with the lexer."}'),
 ('p5', 'm2', 'ses_1', 1700000002004, 1700000002004, '{"type":"tool","callID":"c1","tool":"Bash","state":{"status":"completed","input":{"command":"ls src"},"output":"lexer.rs\nmain.rs","title":"ls"}}'),
 ('p6', 'm2', 'ses_1', 1700000002005, 1700000002005, '{"type":"tool","callID":"c2","tool":"Edit","state":{"status":"error","input":{"file":"src/lexer.rs"},"output":"no such file"}}'),
 ('p7', 'm2', 'ses_1', 1700000002006, 1700000002006, '{"type":"tool","callID":"c3","tool":"Running","state":{"status":"running","input":{"x":1}}}'),
 ('p8', 'm2', 'ses_1', 1700000002007, 1700000002007, '{"type":"step-finish","reason":"stop"}'),
 ('p9', 'm3', 'ses_1', 1700000003001, 1700000003001, '{"type":"file","mime":"image/png","filename":"shot.png"}'),
 ('p10', 'm3', 'ses_1', 1700000003002, 1700000003002, '{"type":"file","mime":"text/plain","filename":"notes.txt"}'),
 ('p11', 'm4', 'ses_2', 1700000601001, 1700000601001, '{"type":"text","text":"a good message"}'),
 ('p12', 'm4', 'ses_2', 1700000601002, 1700000601002, 'not json either'),
 ('p13', 'm6', 'ses_sub', 1700000701001, 1700000701001, '{"type":"text","text":"subagent text"}');
