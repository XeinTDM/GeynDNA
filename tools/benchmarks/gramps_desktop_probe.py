"""Loaded only by the benchmark copy of Gramps 6.0.8."""

import os
import traceback
from pathlib import Path
from time import perf_counter

from gi.repository import GLib

from gramps.gen.plug import BasePluginManager
from gramps.gui.dbloader import GrampsImportFileDialog

PEOPLE = 12_000
QUERIES = (
    "Example 00001", "Example 12000", "Example 11997", "Example 08345",
    "Example 07121", "Example 05323", "Example 02567", "Example 01821", "Example 00465",
)


def install(vm, app):
    root = Path(os.environ["GRAMPS_COMPARE_DATA"])
    output = Path(os.environ["GRAMPS_COMPARE_OUTPUT"])
    fixture = os.environ["GRAMPS_COMPARE_GEDCOM"]

    def record(metric, milliseconds):
        with output.open("a", encoding="utf-8") as file:
            file.write(f"{metric},{milliseconds:.6f}\n")

    def import_tree(destination):
        destination.mkdir()
        (destination / "database.txt").write_text("sqlite", encoding="utf-8")
        (destination / "name.txt").write_text("Shared fixture", encoding="utf-8")
        vm.db_loader.read_file(str(destination))
        vm._post_load_newdb(str(destination), "x-directory/normal", "Shared fixture")
        assert vm.dbstate.db.get_number_of_people() == 0
        plugin = next(
            item for item in BasePluginManager.get_instance().get_import_plugins()
            if item.get_extension() == "ged"
        )
        dialog = GrampsImportFileDialog.__new__(GrampsImportFileDialog)
        dialog.uistate = vm.uistate
        dialog.dbstate = vm.dbstate
        dialog.do_import(plugin.get_import_function(), fixture)
        vm._ViewManager__post_load()

    def check_tree():
        db = vm.dbstate.db
        assert db.get_number_of_people() == PEOPLE
        assert db.get_number_of_citations() == PEOPLE

    def execute():
        try:
            people_category = vm.get_category("People")
            view = vm.goto_page(people_category, 0)
            assert hasattr(view, "search_bar"), type(view)
            existing = root / "existing"
            if os.environ.get("GRAMPS_COMPARE_PREPARE"):
                import_tree(existing)
                check_tree()
            else:
                start = perf_counter()
                vm.open_activate(str(existing))
                load_ms = (perf_counter() - start) * 1_000
                check_tree()
                assert view.model.total() == PEOPLE
                record("tree_load", load_ms)

                search = view.search_bar
                search.show()
                rule = next(index for index, row in enumerate(search.search_model)
                            if row[0] == "Name contains")
                search.search_list.set_active(rule)
                for index, query in enumerate(QUERIES):
                    start = perf_counter()
                    search.search_text.set_text(query)
                    search.apply_search()
                    search_ms = (perf_counter() - start) * 1_000
                    assert view.model.displayed() == 1, (query, view.model.displayed())
                    if index:
                        record("search", search_ms)
                search.apply_clear(None)
                search.hide()
                vm.close_database(make_backup=False)

                start = perf_counter()
                import_tree(root / "imported")
                import_ms = (perf_counter() - start) * 1_000
                check_tree()
                assert view.model.total() == PEOPLE
                record("import", import_ms)
            vm.close_database(make_backup=False)
            record("done", 0)
        except Exception:
            (root / "gramps-error.txt").write_text(traceback.format_exc(), encoding="utf-8")
        finally:
            app.quit()
        return GLib.SOURCE_REMOVE

    def after_paint(clock):
        clock.disconnect(handler)
        assert not vm.dbstate.is_open()
        record("startup_ready", 0)
        GLib.timeout_add(200, execute)

    clock = vm.window.get_frame_clock()
    handler = clock.connect("after-paint", after_paint)
    vm.window.queue_draw()
