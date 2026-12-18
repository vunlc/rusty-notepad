/*
 * HelloPlugin.c - sample Rusty Notepad plugin.
 *
 * Written exactly like a Notepad++ plugin (PluginInterface.h style): the six
 * exported functions, a FuncItem array and SendMessage() calls on the handles
 * received in setInfo(). See plugins/README.md.
 *
 * Build: plugins/sample/build.sh   ->  plugins/sample/build/HelloPlugin.dylib
 */

#include "RustyNotepadPlugin.h"

/* Scintilla message numbers used here (values from Scintilla.h). */
#ifndef SCI_REPLACESEL
#define SCI_REPLACESEL 2170
#endif
#ifndef SCN_UPDATEUI
#define SCN_UPDATEUI 2007
#endif

/* Private query understood by this plugin's messageProc():
 *   messageProc(HELLOPLUGIN_GETCOUNTER, which, (LPARAM)(intptr_t*)out)
 *   which: 0 = NPPN_READY count, 1 = NPPN_FILESAVED count,
 *          2 = SCN_UPDATEUI count, 3 = last idFrom seen with NPPN_FILESAVED,
 *          4 = 1 if the last SCN_UPDATEUI came from the second view, else 0
 *          5 = NPPN_SHUTDOWN count
 * Writes the value into *out and returns TRUE. */
#define HELLOPLUGIN_GETCOUNTER (WM_USER + 7001)

#define NB_FUNC 5

static const char PLUGIN_NAME[] = "Hello Plugin";
static const char HELLO_TEXT[] = "Hello, Rusty Notepad!";

static NppData nppData;
static FuncItem funcItem[NB_FUNC];
static ShortcutKey insertHelloKey = { true, true, false, 'H' }; /* Cmd+Option+H */

static intptr_t readyCount = 0;
static intptr_t savedCount = 0;
static intptr_t updateUICount = 0;
static intptr_t lastSavedBufferID = 0;
static intptr_t lastUpdateFromSecond = 0;
static intptr_t shutdownCount = 0;
static bool toggleChecked = true;

static HWND getCurrentScintilla(void)
{
	int which = -1;
	SendMessage(nppData._nppHandle, NPPM_GETCURRENTSCINTILLA, 0, (LPARAM)&which);
	if (which == -1)
		return NULL;
	return (which == 0) ? nppData._scintillaMainHandle : nppData._scintillaSecondHandle;
}

static void insertHello(void)
{
	HWND curScintilla = getCurrentScintilla();
	if (!curScintilla)
		return;
	SendMessage(curScintilla, SCI_REPLACESEL, 0, (LPARAM)HELLO_TEXT);
}

static void showCurrentPath(void)
{
	char path[MAX_PATH] = { '\0' };
	if (!SendMessage(nppData._nppHandle, NPPM_GETFULLCURRENTPATH, MAX_PATH, (LPARAM)path))
		lstrcpyn(path, "(no path)", MAX_PATH);
	MessageBox(nppData._nppHandle, path, "Current file path", MB_OK | MB_ICONINFORMATION);
}

static void toggleCheck(void)
{
	toggleChecked = !toggleChecked;
	SendMessage(nppData._nppHandle, NPPM_SETMENUITEMCHECK, (WPARAM)funcItem[4]._cmdID, toggleChecked ? TRUE : FALSE);
}

static void about(void)
{
	char msg[256];
	snprintf(msg, sizeof(msg),
		"%s - sample plugin for Rusty Notepad\n\n"
		"NPPN_READY received: %ld\nNPPN_FILESAVED received: %ld",
		PLUGIN_NAME, (long)readyCount, (long)savedCount);
	MessageBox(nppData._nppHandle, msg, "About Hello Plugin", MB_OK);
}

static void setCommand(int index, const char *name, PFUNCPLUGINCMD func, ShortcutKey *sk, bool checkOnInit)
{
	lstrcpyn(funcItem[index]._itemName, name, menuItemSize);
	funcItem[index]._pFunc = func;
	funcItem[index]._init2Check = checkOnInit;
	funcItem[index]._pShKey = sk;
}

/* ---- exported plugin interface ------------------------------------------ */

RNPP_EXPORT void setInfo(NppData notepadPlusData)
{
	nppData = notepadPlusData;
	RNPP_SET_HOST(notepadPlusData); /* optional: the host already filled rnpp_host */

	setCommand(0, "Insert Hello", insertHello, &insertHelloKey, false);
	setCommand(1, "Show Current File Path", showCurrentPath, NULL, false);
	setCommand(2, "", NULL, NULL, false); /* separator */
	setCommand(3, "About Hello Plugin", about, NULL, false);
	setCommand(4, "Toggle Check Mark", toggleCheck, NULL, toggleChecked);
}

RNPP_EXPORT const char *getName(void)
{
	return PLUGIN_NAME;
}

RNPP_EXPORT FuncItem *getFuncsArray(int *nbF)
{
	*nbF = NB_FUNC;
	return funcItem;
}

RNPP_EXPORT void beNotified(SCNotification *notifyCode)
{
	switch (notifyCode->nmhdr.code)
	{
		case NPPN_READY:
			++readyCount;
			break;
		case NPPN_FILESAVED:
			++savedCount;
			lastSavedBufferID = (intptr_t)notifyCode->nmhdr.idFrom;
			break;
		case NPPN_SHUTDOWN:
			++shutdownCount;
			break;
		case SCN_UPDATEUI:
			++updateUICount;
			lastUpdateFromSecond = (notifyCode->nmhdr.hwndFrom == nppData._scintillaSecondHandle) ? 1 : 0;
			break;
		default:
			break;
	}
}

RNPP_EXPORT LRESULT messageProc(UINT Message, WPARAM wParam, LPARAM lParam)
{
	if (Message == HELLOPLUGIN_GETCOUNTER && lParam)
	{
		intptr_t *out = (intptr_t *)lParam;
		switch (wParam)
		{
			case 0: *out = readyCount; break;
			case 1: *out = savedCount; break;
			case 2: *out = updateUICount; break;
			case 3: *out = lastSavedBufferID; break;
			case 4: *out = lastUpdateFromSecond; break;
			case 5: *out = shutdownCount; break;
			default: return FALSE;
		}
		return TRUE;
	}
	return TRUE;
}

RNPP_EXPORT BOOL isUnicode(void)
{
	return FALSE; /* strings are UTF-8 char */
}
