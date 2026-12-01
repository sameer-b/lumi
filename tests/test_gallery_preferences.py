import pytest
from lumi import gallery_preferences as prefs
from lumi.storage import ConfigError


def test_updates_preserve_other_favorites_and_tags_and_normalize():
    prefs.set_tags('builtin:telemetry',['Work','warm','WORK'])
    prefs.set_favorite('builtin:telemetry',True)
    prefs.set_favorite('builtin:minimal-clock',True)
    prefs.set_favorite('builtin:telemetry',False)
    value=prefs.load()
    assert value['favorites']==['builtin:minimal-clock']
    assert value['tags']['builtin:telemetry']==['work','warm']
    prefs.set_tags('builtin:telemetry',[])
    assert not prefs.load()['tags']


@pytest.mark.parametrize('tags',[['x'*25],['bad\ntext'],['a,b'],['x']*9,[None]])
def test_invalid_tags_do_not_replace_saved_preferences(tags):
    prefs.set_tags('builtin:telemetry',['safe']);before=prefs.CONFIG_FILE.read_bytes()
    with pytest.raises(ConfigError):prefs.set_tags('builtin:telemetry',tags)
    assert prefs.CONFIG_FILE.read_bytes()==before


def test_newer_organization_schema_is_preserved_instead_of_reset():
    import json
    from lumi.storage import UnsupportedSchema
    prefs.CONFIG_FILE.write_text(json.dumps({'schema_version':2,'favorites':[],'tags':{}}))
    before=prefs.CONFIG_FILE.read_bytes()
    with pytest.raises(UnsupportedSchema):prefs.set_favorite('builtin:telemetry',True)
    assert prefs.CONFIG_FILE.read_bytes()==before
