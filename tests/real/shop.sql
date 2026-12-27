create table customers (
  id int not null primary key,
  full_name varchar(80),
  bsn char(9),
  mail varchar(80),
  account varchar(40),
  extra varchar(40),
  note text
);
insert into customers values (1, 'O''Zork, Quibble (junior)', '999900055', 'ada.kestrel@made-up-mail.eu', 'NL73TEST0000000123', '00010100015', 'said: ''yes''); really; "no"');
insert into customers values (2, 'Back\\slash \\', '999900018', null, null, '00010100015', 'line one
line two, call ada.kestrel@made-up-mail.eu
line three');
insert into customers values (3, 'Comma, Semi; Tab	Quote"', '999900006', 'zork.quibble@made-up-mail.eu', 'NL73TEST0000000123', null, '-- INSERT INTO customers VALUES (1');
insert into customers values (4, null, null, null, null, null, null);
insert into customers values (5, '', '999900031', 'x.y@made-up-mail.eu', '', '', '');
create table orders (id int not null primary key, customer_id int, number int, total decimal(8, 2));
insert into orders values (300000001, 1, 300000001, 12.50), (300000002, 2, 300000002, 99.95), (300000003, 3, 300000003, 1.00);
