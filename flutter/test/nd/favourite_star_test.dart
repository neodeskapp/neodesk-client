// The star on a row of Recent, "On this network" and the other lists shows
// as soon as the favourites list loads or changes: it no longer waits for
// the Favorites tab to be opened, and it follows "Add to favorites".

import 'dart:convert';

import 'package:flutter/material.dart';
import 'package:flutter_hbb/common/widgets/nd/nd.dart';
import 'package:flutter_hbb/common/widgets/peer_card.dart' show withFavourite;
import 'package:flutter_hbb/common/widgets/peers_view.dart'
    show LoadEvent, PeersModelName;
import 'package:flutter_hbb/desktop/pages/home/home_widgets.dart';
import 'package:flutter_hbb/models/peer_model.dart';
import 'package:flutter_hbb/models/platform_model.dart';
import 'package:flutter_test/flutter_test.dart';

import 'harness.dart';

const _id = '418205739';

/// What the Rust side sends after main_load_fav_peers.
Future<void> _favouritesLoaded(List<String> ids) => platformFFI.tryHandle({
      'name': LoadEvent.favorite,
      'peers': jsonEncode([
        for (final id in ids) {'id': id, 'hostname': 'host-$id'}
      ]),
    });

void main() {
  testWidgets('the star follows the favourites list', (tester) async {
    final favourites = Peers(
        name: PeersModelName.favorite,
        loadEvent: LoadEvent.favorite,
        getInitPeers: null);
    addTearDown(favourites.dispose);

    await pumpScreen(
      tester,
      SizedBox(
        width: 520,
        height: 45,
        child: withFavourite(
            favourites,
            _id,
            (fav) => NdPeerRow(
                name: 'Reception PC',
                id: _id,
                platform: 'Windows',
                online: true,
                favourite: fav)),
      ),
      size: const Size(600, 200),
    );
    final star = find.byIcon(NdIcons.starFilled);
    expect(star, findsNothing, reason: 'no favourites loaded yet');

    // The list loads (another view asked for it, or "Add to favorites"
    // stored the ID and reloaded it).
    await tester.runAsync(() => _favouritesLoaded(['900100026', _id]));
    await tester.pump();
    expect(star, findsOneWidget, reason: 'the row is a favourite now');

    // "Remove from favorites" reloads the list without the ID.
    await tester.runAsync(() => _favouritesLoaded(['900100026']));
    await tester.pump();
    expect(star, findsNothing, reason: 'the row is no favourite any more');
  });
}
