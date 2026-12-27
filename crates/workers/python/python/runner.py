import os, shutil, sys, traceback
from pyodide.code import eval_code_async

HOME = os.getcwd()
# Where a program's folder is copied for each run.
PROJECT = os.path.join(HOME, "project")
# The script's folder, put first on sys.path as `python script.py` does.
added_path = []


def prepare(code, path, files):
    """Writes the program, and its folder when it has one (`files` is a list of
    [path, Uint8Array] pairs), and runs from there like `python path` would."""
    root = HOME
    if files is not None:
        root = PROJECT
        # Modules imported from the folder last time would otherwise be reused,
        # with their old code.
        for name, module in list(sys.modules.items()):
            if (getattr(module, "__file__", None) or "").startswith(PROJECT + os.sep):
                del sys.modules[name]
        shutil.rmtree(PROJECT, ignore_errors=True)
        for rel, data in files:
            target = os.path.join(PROJECT, rel)
            os.makedirs(os.path.dirname(target), exist_ok=True)
            with open(target, "wb") as f:
                f.write(data.to_bytes())
    script = os.path.join(root, path)
    os.makedirs(os.path.dirname(script), exist_ok=True)
    with open(script, "w", encoding="utf-8") as f:
        f.write(code)
    os.chdir(root)
    while added_path:
        try:
            sys.path.remove(added_path.pop())
        except ValueError:
            pass
    folder = os.path.dirname(script)
    sys.path.insert(0, folder)
    added_path.append(folder)


async def run(code, path, files=None):
    try:
        prepare(code, path, files)
        await eval_code_async(code, {"__name__": "__main__", "__file__": path}, filename=path)
    except SystemExit as e:
        if e.code not in (None, 0):
            print(e.code, file=sys.stderr)
    except BaseException as e:
        tb = e.__traceback__
        while tb and tb.tb_frame.f_code.co_filename != path:
            tb = tb.tb_next
        traceback.print_exception(type(e), e, tb)
    finally:
        sys.stdout.flush()
        sys.stderr.flush()

run
