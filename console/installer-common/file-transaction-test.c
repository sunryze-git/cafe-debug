#include <assert.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "file-transaction.h"

typedef struct {
	char paths[8][64];
	uint8_t *data[8];
	size_t length[8];
	int fail_probe, fail_read, fail_read_call, fail_write, fail_rename_call, fail_remove;
	int read_calls, rename_calls, remove_calls, change_during_stage;
} Mock;

static int find (Mock *mock, const char *path)
{
	for (int i = 0; i < 8; ++i)
		if (mock->paths[i][0] && strcmp (mock->paths[i], path) == 0)
			return i;
	return -1;
}

static int slot (Mock *mock, const char *path)
{
	int found = find (mock, path);
	if (found >= 0)
		return found;
	for (int i = 0; i < 8; ++i)
		if (!mock->paths[i][0]) {
			strcpy (mock->paths[i], path);
			return i;
		}
	return -1;
}

static void put (Mock *mock, const char *path, const char *value)
{
	int i = slot (mock, path);
	assert (i >= 0);
	free (mock->data[i]);
	mock->length[i] = strlen (value);
	mock->data[i] = malloc (mock->length[i]);
	assert (mock->data[i] || mock->length[i] == 0);
	memcpy (mock->data[i], value, mock->length[i]);
}

static int probe (void *context, const char *path)
{
	Mock *mock = context;
	if (mock->fail_probe)
		return -1;
	return find (mock, path) >= 0 ? 1 : 0;
}

static int read_data (void *context, const char *path, uint8_t **data, size_t *length)
{
	Mock *mock = context;
	int i = find (mock, path);
	++mock->read_calls;
	if (mock->fail_read || mock->read_calls == mock->fail_read_call || i < 0)
		return 0;
	*data = malloc (mock->length[i] ? mock->length[i] : 1);
	assert (*data);
	memcpy (*data, mock->data[i], mock->length[i]);
	*length = mock->length[i];
	return 1;
}

static int write_data (void *context, const char *path, const uint8_t *data, size_t length)
{
	Mock *mock = context;
	if (mock->fail_write)
		return 0;
	if (mock->change_during_stage && !strcmp (path, "target.new"))
		put (mock, "target", "changed");
	int i = slot (mock, path);
	if (i < 0)
		return 0;
	uint8_t *copy = malloc (length ? length : 1);
	if (!copy)
		return 0;
	memcpy (copy, data, length);
	free (mock->data[i]);
	mock->data[i] = copy;
	mock->length[i] = length;
	return 1;
}

static int rename_data (void *context, const char *from, const char *to)
{
	Mock *mock = context;
	++mock->rename_calls;
	int source = find (mock, from);
	if (mock->rename_calls == mock->fail_rename_call || source < 0 || find (mock, to) >= 0)
		return -1;
	int target = slot (mock, to);
	if (target < 0)
		return -1;
	strcpy (mock->paths[target], to);
	strcpy (mock->paths[source], "");
	mock->data[target] = mock->data[source];
	mock->length[target] = mock->length[source];
	mock->data[source] = NULL;
	mock->length[source] = 0;
	return 0;
}

static int remove_data (void *context, const char *path)
{
	Mock *mock = context;
	++mock->remove_calls;
	if (mock->fail_remove)
		return -1;
	int i = find (mock, path);
	if (i < 0)
		return -1;
	free (mock->data[i]);
	mock->data[i] = NULL;
	mock->length[i] = 0;
	mock->paths[i][0] = 0;
	return 0;
}

static void release_data (void *context, uint8_t *data)
{
	(void) context;
	free (data);
}

static InstallerFileOps ops_for (Mock *mock)
{
	return (InstallerFileOps) { mock, probe, read_data, write_data, rename_data, remove_data, release_data };
}

static void assert_file (Mock *mock, const char *path, const char *expected)
{
	int i = find (mock, path);
	assert (i >= 0);
	assert (mock->length[i] == strlen (expected));
	assert (memcmp (mock->data[i], expected, mock->length[i]) == 0);
}

static void clean (Mock *mock)
{
	for (int i = 0; i < 8; ++i)
		free (mock->data[i]);
}

static int replace (Mock *mock)
{
	InstallerFileOps ops = ops_for (mock);
	return installer_replace (&ops, "target", "target.new", "target.bak",
				  (const uint8_t *) "old", 3, (const uint8_t *) "replacement", 11);
}

int main (void)
{
	Mock mock = { 0 };
	InstallerFileOps ops = ops_for (&mock);
	assert (installer_replace (&ops, "target", "target.new", "target.bak", NULL, 0,
				   (const uint8_t *) "new", 3)
		== 1);
	assert_file (&mock, "target", "new");
	assert (find (&mock, "target.bak") < 0);
	clean (&mock);

	for (int restore_fails = 0; restore_fails <= 1; ++restore_fails) {
		mock = (Mock) { .change_during_stage = 1, .fail_rename_call = restore_fails ? 2 : 0 };
		put (&mock, "target", "old");
		assert (!replace (&mock));
		assert_file (&mock, restore_fails ? "target.rollback" : "target", "changed");
		assert_file (&mock, "target.bak", "old");
		assert (find (&mock, "target.new") < 0);
		clean (&mock);
	}

	for (int fail = 1; fail <= 4; ++fail) {
		mock = (Mock) { .fail_read_call = fail };
		put (&mock, "target", "old");
		assert (!replace (&mock));
		assert_file (&mock, "target", "old");
		clean (&mock);
	}
	mock = (Mock) { 0 };
	put (&mock, "target", "old");
	put (&mock, "target.new", "unrelated");
	assert (!replace (&mock));
	assert_file (&mock, "target.new", "unrelated");
	assert_file (&mock, "target", "old");
	clean (&mock);

	mock = (Mock) { 0 };
	put (&mock, "target", "old");
	mock.fail_write = 1;
	assert (!replace (&mock));
	assert_file (&mock, "target", "old");
	clean (&mock);

	mock = (Mock) { 0 };
	put (&mock, "target", "old");
	mock.fail_rename_call = 2;
	assert (!replace (&mock));
	assert_file (&mock, "target", "old");
	assert_file (&mock, "target.bak", "old");
	clean (&mock);

	mock = (Mock) { 0 };
	put (&mock, "target", "old");
	mock.fail_read_call = 5;
	assert (!replace (&mock));
	assert_file (&mock, "target.new", "replacement");
	assert_file (&mock, "target", "old");
	assert_file (&mock, "target.bak", "old");
	clean (&mock);

	mock = (Mock) { 0 };
	put (&mock, "target", "old");
	mock.fail_read_call = 5;
	mock.fail_rename_call = 3;
	assert (!replace (&mock));
	assert_file (&mock, "target", "replacement");
	assert_file (&mock, "target.rollback", "old");
	assert_file (&mock, "target.bak", "old");
	clean (&mock);

	mock = (Mock) { 0 };
	put (&mock, "target", "old");
	assert (replace (&mock));
	assert_file (&mock, "target", "replacement");
	assert_file (&mock, "target.bak", "old");
	clean (&mock);

	mock = (Mock) { 0 };
	put (&mock, "target", "old");
	mock.fail_remove = 1;
	assert (replace (&mock) == 2);
	assert_file (&mock, "target", "replacement");
	assert_file (&mock, "target.rollback", "old");
	clean (&mock);

	mock = (Mock) { 0 };
	put (&mock, "target", "old");
	put (&mock, "target.bak", "different");
	assert (!replace (&mock));
	assert_file (&mock, "target", "old");
	clean (&mock);

	puts ("file transaction tests passed");
	return 0;
}
