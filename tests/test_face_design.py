from copy import deepcopy
from datetime import datetime
import pytest

from lumi import faces
from lumi.face_design import expand
from lumi.widgets import DrawContext


def document():
    doc = faces.get('builtin:minimal-clock')
    doc.update(schema_version=3, palette={'label': '#123456'}, variables={'title': 'Workstation', 'size': 24},
               groups={'heading': [{'type': 'text', 'text': '${title}', 'pos': [200, 100],
                                     'size': '$variable.size', 'color': '$palette.label'}]})
    doc['layout']['widgets'] = [{'type': 'group', 'group': 'heading', 'offset': [20, 10]}]
    return doc


def test_declarative_expansion_preserves_source_and_matches_concrete_render():
    doc = document()
    original = deepcopy(doc)
    checked = faces.validate(doc)
    assert doc == original
    assert checked['groups'] == original['groups']
    concrete = expand(doc)
    assert concrete == [{'type': 'text', 'text': 'Workstation', 'pos': [220, 110], 'size': 24, 'color': '#123456'}]
    plain = {k: v for k, v in doc.items() if k not in {'palette', 'variables', 'groups'}}
    plain['schema_version'] = 2
    plain['layout']['widgets'] = concrete
    ctx = DrawContext(480, datetime.now(), faces.sample_metrics())
    assert faces.compile_layout(doc).render(ctx).tobytes() == faces.compile_layout(plain).render(ctx).tobytes()
    faces.check_budget(doc)


@pytest.mark.parametrize('mutate', [
    lambda d: d.update(variables={'size': float('nan')}),
    lambda d: d.update(variables={'size': True}),
    lambda d: d.update(palette={'label': 'red'}),
    lambda d: d['groups']['heading'][0].update(size='$variable.missing'),
    lambda d: d['groups']['heading'][0].update(color='$palette.missing'),
    lambda d: d['groups']['heading'][0].update(text='${missing}'),
    lambda d: d['groups']['heading'][0].update(type='group', group='heading'),
    lambda d: d['layout']['widgets'][0].update(offset=[400, 0]),
    lambda d: d['layout']['widgets'][0].update(offset=[1.5, 0]),
    lambda d: d['layout']['widgets'][0].update(group='missing'),
    lambda d: d['groups'].update(unused=[{'type': 'script', 'path': '/tmp/code'}]),
    lambda d: d['layout'].update(widgets=d['layout']['widgets'] * 33),
    lambda d: d['groups'].update(heading=d['groups']['heading'] * 17) or d['layout'].update(widgets=d['layout']['widgets'] * 2),
])
def test_invalid_design_is_rejected(mutate):
    doc = document()
    mutate(doc)
    with pytest.raises(faces.FaceError):
        faces.validate(doc)


def test_variables_are_literals_without_recursive_evaluation():
    doc = document()
    doc['variables']['title'] = '${size} __import__("os")'
    assert expand(doc)[0]['text'] == '${size} __import__("os")'
